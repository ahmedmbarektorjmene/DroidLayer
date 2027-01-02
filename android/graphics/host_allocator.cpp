// Host-side dma-buf allocator for DroidLayer's droidlayer GPU forwarding.
//
// It speaks the small request/response protocol defined in common.h on a
// SOCK_SEQPACKET socket. GPU-only buffers with a DRM modifier are real
// Vulkan images exported as dma-bufs on the host GPU. CPU-mappable linear
// buffers are memfd/udmabuf dma-bufs that the host Vulkan driver imports with
// VK_EXT_external_memory_dma_buf.
//
// Usage: droidlayer-gpu-allocator --socket PATH [--render-node PATH]

#include <vulkan/vulkan.h>
#include <linux/udmabuf.h>

#include <algorithm>
#include <cerrno>
#include <csignal>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <climits>
#include <map>
#include <string>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#include <vector>

namespace droidlayer::graphics {
constexpr uint32_t kAllocOpCreate = 1;
constexpr uint32_t kAllocOpExport = 2;
constexpr uint32_t kAllocOpDestroy = 3;
constexpr uint32_t kAllocOpCreateLinear = 4;
constexpr uint32_t kDrmFormatYvu420 = 0x32315659u;
struct AllocatorRequestLinear {
    uint32_t op = kAllocOpCreateLinear;
    uint32_t reserved = 0;
    uint64_t size = 0;
};
static_assert(sizeof(AllocatorRequestLinear) == 16);
struct AllocatorRequestCreate {
    uint32_t op = kAllocOpCreate;
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t ahbFormat = 0;
    uint64_t drmModifier = 0;
};
static_assert(sizeof(AllocatorRequestCreate) == 24);
struct AllocatorRequestHandle {
    uint32_t op = 0;
    uint32_t handle = 0;
};
static_assert(sizeof(AllocatorRequestHandle) == 8);
struct AllocatorResponse {
    int32_t status = 0;
    uint32_t handle = 0;
    uint32_t width = 0;
    uint32_t height = 0;
    uint32_t stride = 0;
    uint32_t ahbFormat = 0;
    uint32_t drmFourcc = 0;
    uint32_t drmModifierBacked = 0;
    uint64_t modifier = 0;
    uint64_t offset = 0;
    uint64_t size = 0;
};
static_assert(sizeof(AllocatorResponse) == 56);
inline uint64_t alignUp(uint64_t value, uint64_t alignment) {
    return (value + alignment - 1) & ~(alignment - 1);
}
}  // namespace droidlayer::graphics
using namespace droidlayer::graphics;

namespace {

PFN_vkGetMemoryFdKHR p_vkGetMemoryFdKHR = nullptr;
PFN_vkGetImageDrmFormatModifierPropertiesEXT p_vkGetImageDrmFormatModifierPropertiesEXT = nullptr;

VkInstance gInstance = VK_NULL_HANDLE;
VkPhysicalDevice gPhysical = VK_NULL_HANDLE;
VkDevice gDevice = VK_NULL_HANDLE;
VkPhysicalDeviceMemoryProperties gMemoryProperties{};

struct Allocation {
    VkImage image = VK_NULL_HANDLE;
    VkDeviceMemory memory = VK_NULL_HANDLE;
};

std::map<uint32_t, Allocation> gAllocations;
uint32_t gNextHandle = 1;

void logLine(const char* fmt, ...) {
    va_list args;
    va_start(args, fmt);
    fprintf(stderr, "droidlayer-gpu-allocator: ");
    vfprintf(stderr, fmt, args);
    fprintf(stderr, "\n");
    fflush(stderr);
    va_end(args);
}

struct FormatInfo {
    VkFormat vkFormat;
    uint32_t fourcc;
    uint32_t bpp;
    bool colorAttachment;
};

bool formatInfoForAhb(uint32_t ahbFormat, FormatInfo* out) {
    switch (ahbFormat) {
        case 1:  // RGBA_8888 / ABGR8888
            *out = {VK_FORMAT_R8G8B8A8_UNORM, 0x34324241u, 4, true};
            return true;
        case 2:  // RGBX_8888 / XBGR8888
            *out = {VK_FORMAT_R8G8B8A8_UNORM, 0x34324258u, 4, true};
            return true;
        case 4:  // RGB_565
            *out = {VK_FORMAT_R5G6B5_UNORM_PACK16, 0x36314752u, 2, true};
            return true;
        case 5:  // BGRA_8888 / ARGB8888
            *out = {VK_FORMAT_B8G8R8A8_UNORM, 0x34325241u, 4, true};
            return true;
        case 22:  // RGBA_FP16
            *out = {VK_FORMAT_R16G16B16A16_SFLOAT, 0x48344241u, 8, true};
            return true;
        case 43:  // RGBA_1010102
            *out = {VK_FORMAT_A2B10G10R10_UNORM_PACK32, 0x30334241u, 4, true};
            return true;
        case 56:  // R_8
            *out = {VK_FORMAT_R8_UNORM, 0x20203852u, 1, false};
            return true;
        default:
            return false;
    }
}

bool hasInstanceExtension(const char* name) {
    uint32_t count = 0;
    if (vkEnumerateInstanceExtensionProperties(nullptr, &count, nullptr) != VK_SUCCESS) {
        return false;
    }
    std::vector<VkExtensionProperties> props(count);
    if (vkEnumerateInstanceExtensionProperties(nullptr, &count, props.data()) != VK_SUCCESS) {
        return false;
    }
    for (const auto& prop : props) {
        if (std::strcmp(prop.extensionName, name) == 0) return true;
    }
    return false;
}

std::string pciForRenderNode(const std::string& renderNode) {
    if (renderNode.empty()) return {};
    std::string name = renderNode.substr(renderNode.find_last_of('/') + 1);
    std::string link = "/sys/class/drm/" + name + "/device";
    char target[PATH_MAX] = {};
    ssize_t n = readlink(link.c_str(), target, sizeof(target) - 1);
    if (n <= 0) return {};
    std::string resolved(target, static_cast<size_t>(n));
    auto slash = resolved.find_last_of('/');
    return slash == std::string::npos ? resolved : resolved.substr(slash + 1);
}

bool initVulkan(const std::string& renderNode, const std::string& requestedGpu) {
    VkApplicationInfo app{};
    app.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO;
    app.pApplicationName = "droidlayer-gpu-allocator";
    app.apiVersion = VK_API_VERSION_1_3;

    const bool pciBusInfo = hasInstanceExtension(VK_EXT_PCI_BUS_INFO_EXTENSION_NAME);
    std::vector<const char*> instanceExts = {
            VK_KHR_EXTERNAL_MEMORY_CAPABILITIES_EXTENSION_NAME,
            VK_KHR_GET_PHYSICAL_DEVICE_PROPERTIES_2_EXTENSION_NAME,
    };
    if (pciBusInfo) instanceExts.push_back(VK_EXT_PCI_BUS_INFO_EXTENSION_NAME);
    VkInstanceCreateInfo ici{};
    ici.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
    ici.pApplicationInfo = &app;
    ici.enabledExtensionCount = static_cast<uint32_t>(instanceExts.size());
    ici.ppEnabledExtensionNames = instanceExts.data();
    VkResult result = vkCreateInstance(&ici, nullptr, &gInstance);
    if (result != VK_SUCCESS) {
        logLine("vkCreateInstance failed: %d", result);
        return false;
    }

    uint32_t count = 0;
    result = vkEnumeratePhysicalDevices(gInstance, &count, nullptr);
    if (result != VK_SUCCESS || count == 0) {
        logLine("no Vulkan physical device");
        return false;
    }
    std::vector<VkPhysicalDevice> devices(count);
    vkEnumeratePhysicalDevices(gInstance, &count, devices.data());
    std::string wantedPci = requestedGpu;
    if (wantedPci.empty()) wantedPci = pciForRenderNode(renderNode);
    PFN_vkGetPhysicalDeviceProperties2 getProperties2 =
            reinterpret_cast<PFN_vkGetPhysicalDeviceProperties2>(
                    vkGetInstanceProcAddr(gInstance, "vkGetPhysicalDeviceProperties2"));
    gPhysical = VK_NULL_HANDLE;
    for (auto device : devices) {
        VkPhysicalDeviceProperties props{};
        vkGetPhysicalDeviceProperties(device, &props);
        if (wantedPci.empty()) {
            if (gPhysical == VK_NULL_HANDLE) gPhysical = device;
            continue;
        }
        if (pciBusInfo && getProperties2) {
            VkPhysicalDevicePCIBusInfoPropertiesEXT pci{};
            pci.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PCI_BUS_INFO_PROPERTIES_EXT;
            VkPhysicalDeviceProperties2 props2{};
            props2.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2;
            props2.pNext = &pci;
            getProperties2(device, &props2);
            char address[32] = {};
            std::snprintf(address, sizeof(address), "%04x:%02x:%02x.%x", pci.pciDomain,
                          pci.pciBus, pci.pciDevice, pci.pciFunction);
            if (wantedPci == address) {
                gPhysical = device;
                break;
            }
        } else if (gPhysical == VK_NULL_HANDLE) {
            gPhysical = device;
        }
    }
    if (gPhysical == VK_NULL_HANDLE) {
        logLine("no Vulkan device matches GPU %s; using first device", wantedPci.c_str());
        gPhysical = devices[0];
    }
    if (!wantedPci.empty() && pciBusInfo) {
        logLine("selected Vulkan device for GPU %s", wantedPci.c_str());
    }
    VkPhysicalDeviceProperties props{};
    vkGetPhysicalDeviceProperties(gPhysical, &props);
    vkGetPhysicalDeviceMemoryProperties(gPhysical, &gMemoryProperties);

    uint32_t familyCount = 0;
    vkGetPhysicalDeviceQueueFamilyProperties(gPhysical, &familyCount, nullptr);
    std::vector<VkQueueFamilyProperties> families(familyCount);
    vkGetPhysicalDeviceQueueFamilyProperties(gPhysical, &familyCount, families.data());
    uint32_t queueFamily = UINT32_MAX;
    for (uint32_t i = 0; i < familyCount; i++) {
        if (families[i].queueCount > 0 &&
            (families[i].queueFlags & (VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT))) {
            queueFamily = i;
            break;
        }
    }
    if (queueFamily == UINT32_MAX) {
        logLine("no Vulkan queue family on %s", props.deviceName);
        return false;
    }
    float priority = 1.0f;
    VkDeviceQueueCreateInfo qci{};
    qci.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO;
    qci.queueFamilyIndex = queueFamily;
    qci.queueCount = 1;
    qci.pQueuePriorities = &priority;

    const char* deviceExts[] = {
            VK_KHR_EXTERNAL_MEMORY_EXTENSION_NAME,
            VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME,
            VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME,
            VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME,
            VK_KHR_IMAGE_FORMAT_LIST_EXTENSION_NAME,
    };
    VkDeviceCreateInfo dci{};
    dci.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO;
    dci.queueCreateInfoCount = 1;
    dci.pQueueCreateInfos = &qci;
    dci.enabledExtensionCount = 5;
    dci.ppEnabledExtensionNames = deviceExts;
    result = vkCreateDevice(gPhysical, &dci, nullptr, &gDevice);
    if (result != VK_SUCCESS) {
        logLine("vkCreateDevice failed: %d", result);
        return false;
    }
    p_vkGetMemoryFdKHR = reinterpret_cast<PFN_vkGetMemoryFdKHR>(
            vkGetDeviceProcAddr(gDevice, "vkGetMemoryFdKHR"));
    p_vkGetImageDrmFormatModifierPropertiesEXT =
            reinterpret_cast<PFN_vkGetImageDrmFormatModifierPropertiesEXT>(
                    vkGetDeviceProcAddr(gDevice, "vkGetImageDrmFormatModifierPropertiesEXT"));
    if (!p_vkGetMemoryFdKHR || !p_vkGetImageDrmFormatModifierPropertiesEXT) {
        logLine("missing Vulkan external-memory device functions");
        return false;
    }
    logLine("using %s", props.deviceName);
    return true;
}

bool modifierSupported(VkFormat format, uint64_t modifier) {
    VkDrmFormatModifierPropertiesListEXT list{};
    list.sType = VK_STRUCTURE_TYPE_DRM_FORMAT_MODIFIER_PROPERTIES_LIST_EXT;
    VkFormatProperties2 props{};
    props.sType = VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_2;
    props.pNext = &list;
    vkGetPhysicalDeviceFormatProperties2(gPhysical, format, &props);
    if (list.drmFormatModifierCount == 0) return false;
    std::vector<VkDrmFormatModifierPropertiesEXT> mods(list.drmFormatModifierCount);
    list.pDrmFormatModifierProperties = mods.data();
    vkGetPhysicalDeviceFormatProperties2(gPhysical, format, &props);
    for (const auto& mod : mods) {
        if (mod.drmFormatModifier == modifier) return true;
    }
    return false;
}

uint32_t findMemoryType(uint32_t typeBits, VkMemoryPropertyFlags preferred) {
    uint32_t fallback = UINT32_MAX;
    for (uint32_t i = 0; i < gMemoryProperties.memoryTypeCount; i++) {
        if (!(typeBits & (1u << i))) continue;
        const auto flags = gMemoryProperties.memoryTypes[i].propertyFlags;
        if ((flags & preferred) == preferred) return i;
        if (fallback == UINT32_MAX) fallback = i;
    }
    return fallback;
}

int createUdmabuf(uint64_t size, uint64_t* strideOut, uint64_t* offsetOut, uint64_t* sizeOut,
                  uint64_t* modifierOut, uint32_t* fourccOut, uint32_t* modifierBackedOut) {
    // udmabuf requires a page-aligned backing memfd; small buffers such as
    // blur intermediates are not naturally page multiples.
    const long pageSize = sysconf(_SC_PAGESIZE);
    if (pageSize <= 0) return -EINVAL;
    const uint64_t pageMask = static_cast<uint64_t>(pageSize) - 1;
    if (size > UINT64_MAX - pageMask) return -EOVERFLOW;
    const uint64_t mapSize = (size + pageMask) & ~pageMask;
    int memfd = memfd_create("droidlayer-gpu-linear", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (memfd < 0) return -errno;
    if (ftruncate(memfd, static_cast<off_t>(mapSize)) != 0) {
        int err = -errno;
        close(memfd);
        return err;
    }
    if (fcntl(memfd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL) != 0) {
        int err = -errno;
        close(memfd);
        return err;
    }
    int udmabufFd = open("/dev/udmabuf", O_RDWR | O_CLOEXEC);
    if (udmabufFd < 0) {
        int err = -errno;
        close(memfd);
        return err;
    }
    udmabuf_create create{};
    create.memfd = static_cast<uint32_t>(memfd);
    create.flags = UDMABUF_FLAGS_CLOEXEC;
    create.offset = 0;
    create.size = mapSize;
    int dmabufFd = ioctl(udmabufFd, UDMABUF_CREATE, &create);
    int err = -errno;
    close(udmabufFd);
    close(memfd);
    if (dmabufFd < 0) return err;
    *strideOut = strideOut ? *strideOut : 0;  // set by caller
    *offsetOut = 0;
    *sizeOut = mapSize;
    *modifierOut = 0;
    *modifierBackedOut = 0;
    (void)fourccOut;
    return dmabufFd;
}

int allocateVulkanBlockLinear(uint32_t width, uint32_t height, uint32_t ahbFormat,
                              uint64_t requestedModifier, uint32_t* handleOut,
                              uint32_t* fourccOut, uint32_t* strideOut, uint64_t* offsetOut,
                              uint64_t* sizeOut, uint64_t* actualModifierOut) {
    FormatInfo fmt{};
    if (!formatInfoForAhb(ahbFormat, &fmt) || fmt.bpp == 0) return -EINVAL;
    if (!modifierSupported(fmt.vkFormat, requestedModifier)) return -ENOTSUP;

    VkExternalMemoryImageCreateInfo external{};
    external.sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO;
    external.handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;
    VkImageDrmFormatModifierListCreateInfoEXT modifierList{};
    modifierList.sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_LIST_CREATE_INFO_EXT;
    modifierList.drmFormatModifierCount = 1;
    modifierList.pDrmFormatModifiers = &requestedModifier;
    external.pNext = &modifierList;

    VkImageCreateInfo imageInfo{};
    imageInfo.sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO;
    imageInfo.pNext = &external;
    imageInfo.imageType = VK_IMAGE_TYPE_2D;
    imageInfo.format = fmt.vkFormat;
    imageInfo.extent = {width, height, 1};
    imageInfo.mipLevels = 1;
    imageInfo.arrayLayers = 1;
    imageInfo.samples = VK_SAMPLE_COUNT_1_BIT;
    imageInfo.tiling = VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT;
    imageInfo.usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT |
                      VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    if (fmt.colorAttachment) imageInfo.usage |= VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT;
    imageInfo.sharingMode = VK_SHARING_MODE_EXCLUSIVE;

    VkImage image = VK_NULL_HANDLE;
    VkResult result = vkCreateImage(gDevice, &imageInfo, nullptr, &image);
    if (result != VK_SUCCESS) {
        logLine("vkCreateImage(%ux%u fmt=%u mod=%llx) failed: %d", width, height, ahbFormat,
                (unsigned long long)requestedModifier, result);
        return -EIO;
    }

    VkImageDrmFormatModifierPropertiesEXT modifierProps{};
    modifierProps.sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_PROPERTIES_EXT;
    result = p_vkGetImageDrmFormatModifierPropertiesEXT(gDevice, image, &modifierProps);
    if (result != VK_SUCCESS) {
        vkDestroyImage(gDevice, image, nullptr);
        return -EIO;
    }

    VkMemoryRequirements requirements{};
    vkGetImageMemoryRequirements(gDevice, image, &requirements);

    VkMemoryDedicatedAllocateInfo dedicated{};
    dedicated.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO;
    dedicated.image = image;
    VkExportMemoryAllocateInfo exportInfo{};
    exportInfo.sType = VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO;
    exportInfo.pNext = &dedicated;
    exportInfo.handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;
    VkMemoryAllocateInfo allocInfo{};
    allocInfo.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO;
    allocInfo.pNext = &exportInfo;
    allocInfo.allocationSize = requirements.size;
    const uint32_t memoryType =
            findMemoryType(requirements.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (memoryType == UINT32_MAX) {
        vkDestroyImage(gDevice, image, nullptr);
        return -ENOMEM;
    }
    allocInfo.memoryTypeIndex = memoryType;
    VkDeviceMemory memory = VK_NULL_HANDLE;
    result = vkAllocateMemory(gDevice, &allocInfo, nullptr, &memory);
    if (result != VK_SUCCESS) {
        vkDestroyImage(gDevice, image, nullptr);
        return -ENOMEM;
    }
    result = vkBindImageMemory(gDevice, image, memory, 0);
    if (result != VK_SUCCESS) {
        vkFreeMemory(gDevice, memory, nullptr);
        vkDestroyImage(gDevice, image, nullptr);
        return -EIO;
    }

    VkImageSubresource subresource{};
    subresource.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    VkSubresourceLayout layout{};
    vkGetImageSubresourceLayout(gDevice, image, &subresource, &layout);

    VkMemoryGetFdInfoKHR getFd{};
    getFd.sType = VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR;
    getFd.memory = memory;
    getFd.handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;
    int dmabufFd = -1;
    result = p_vkGetMemoryFdKHR(gDevice, &getFd, &dmabufFd);
    if (result != VK_SUCCESS || dmabufFd < 0) {
        vkFreeMemory(gDevice, memory, nullptr);
        vkDestroyImage(gDevice, image, nullptr);
        return -EIO;
    }
    off_t end = lseek(dmabufFd, 0, SEEK_END);
    const uint64_t allocationSize =
            end > 0 ? static_cast<uint64_t>(end) : static_cast<uint64_t>(requirements.size);

    const uint32_t handle = gNextHandle++;
    if (gNextHandle == 0) gNextHandle = 1;
    gAllocations[handle] = Allocation{image, memory};
    *handleOut = handle;
    *fourccOut = fmt.fourcc;
    *strideOut = static_cast<uint32_t>(layout.rowPitch);
    *offsetOut = static_cast<uint64_t>(layout.offset);
    *sizeOut = allocationSize;
    *actualModifierOut = modifierProps.drmFormatModifier;
    return dmabufFd;
}

void destroyAllocation(uint32_t handle) {
    auto it = gAllocations.find(handle);
    if (it == gAllocations.end()) return;
    if (it->second.memory != VK_NULL_HANDLE) vkFreeMemory(gDevice, it->second.memory, nullptr);
    if (it->second.image != VK_NULL_HANDLE) vkDestroyImage(gDevice, it->second.image, nullptr);
    gAllocations.erase(it);
}

bool sendResponse(int socket, const AllocatorResponse& response, int fd) {
    char control[CMSG_SPACE(sizeof(int))] = {};
    iovec iov{};
    iov.iov_base = const_cast<AllocatorResponse*>(&response);
    iov.iov_len = sizeof(response);
    msghdr message{};
    message.msg_iov = &iov;
    message.msg_iovlen = 1;
    if (fd >= 0) {
        message.msg_control = control;
        message.msg_controllen = sizeof(control);
        cmsghdr* header = CMSG_FIRSTHDR(&message);
        header->cmsg_level = SOL_SOCKET;
        header->cmsg_type = SCM_RIGHTS;
        header->cmsg_len = CMSG_LEN(sizeof(int));
        std::memcpy(CMSG_DATA(header), &fd, sizeof(fd));
    }
    ssize_t sent;
    do {
        sent = sendmsg(socket, &message, MSG_NOSIGNAL);
    } while (sent < 0 && errno == EINTR);
    return sent == static_cast<ssize_t>(sizeof(response));
}

void serveConnection(int sock) {
    uint8_t request[64] = {};
    ssize_t received = recv(sock, request, sizeof(request), 0);
    if (received <= 0) return;
    AllocatorResponse response{};
    int fd = -1;

    uint32_t op = 0;
    std::memcpy(&op, request, sizeof(op));
    if (op == kAllocOpCreate && received >= static_cast<ssize_t>(sizeof(AllocatorRequestCreate))) {
        AllocatorRequestCreate req{};
        std::memcpy(&req, request, sizeof(req));
        response.width = req.width;
        response.height = req.height;
        response.ahbFormat = req.ahbFormat;
        if (req.width == 0 || req.height == 0 || req.width > 16384 || req.height > 16384) {
            response.status = -EINVAL;
        } else if (req.ahbFormat == kDrmFormatYvu420) {
            if (req.drmModifier != 0) {
                response.status = -EINVAL;
            } else {
                const uint64_t lumaStride = alignUp(req.width, 256);
                const uint64_t chromaStride = lumaStride / 2;
                const uint64_t chromaHeight = (static_cast<uint64_t>(req.height) + 1) / 2;
                const uint64_t size =
                        lumaStride * req.height + 2 * chromaStride * chromaHeight;
                uint64_t stride = lumaStride;
                uint64_t offset = 0, actualSize = 0, modifier = 0;
                uint32_t fourcc = 0, modifierBacked = 0;
                fd = createUdmabuf(size, &stride, &offset, &actualSize, &modifier, &fourcc,
                                   &modifierBacked);
                if (fd >= 0) {
                    uint32_t handle = gNextHandle++;
                    if (gNextHandle == 0) gNextHandle = 1;
                    response.status = 0;
                    response.handle = handle;
                    response.stride = static_cast<uint32_t>(lumaStride);
                    response.drmFourcc = kDrmFormatYvu420;
                    response.drmModifierBacked = 0;
                    response.modifier = 0;
                    response.offset = 0;
                    response.size = actualSize;
                } else {
                    response.status = fd;
                    fd = -1;
                }
            }
        } else {
            FormatInfo fmt{};
            if (!formatInfoForAhb(req.ahbFormat, &fmt)) {
                response.status = -EINVAL;
            } else if (req.drmModifier != 0) {
                uint32_t fourcc = 0;
                uint64_t offset = 0, size = 0, modifier = 0;
                fd = allocateVulkanBlockLinear(req.width, req.height, req.ahbFormat,
                                               req.drmModifier, &response.handle, &fourcc,
                                               &response.stride, &offset, &size, &modifier);
                if (fd >= 0) {
                    response.status = 0;
                    response.drmFourcc = fourcc;
                    response.drmModifierBacked = 1;
                    response.modifier = modifier;
                    response.offset = offset;
                    response.size = size;
                } else {
                    response.status = fd;
                    fd = -1;
                }
            } else {
                uint64_t stride = alignUp(static_cast<uint64_t>(req.width) * fmt.bpp, 256);
                const uint64_t size = stride * req.height;
                uint64_t offset = 0, actualSize = 0, modifier = 0;
                uint32_t modifierBacked = 0;
                fd = createUdmabuf(size, &stride, &offset, &actualSize, &modifier, &fmt.fourcc,
                                   &modifierBacked);
                if (fd >= 0) {
                    uint32_t handle = gNextHandle++;
                    if (gNextHandle == 0) gNextHandle = 1;
                    response.status = 0;
                    response.handle = handle;
                    response.stride = static_cast<uint32_t>(stride);
                    response.drmFourcc = fmt.fourcc;
                    response.drmModifierBacked = 0;
                    response.modifier = 0;
                    response.offset = 0;
                    response.size = actualSize;
                } else {
                    response.status = fd;
                    fd = -1;
                }
            }
        }
    } else if (op == kAllocOpCreateLinear &&
               received >= static_cast<ssize_t>(sizeof(AllocatorRequestLinear))) {
        AllocatorRequestLinear req{};
        std::memcpy(&req, request, sizeof(req));
        constexpr uint64_t kMaxLinearAllocation = 1024ULL * 1024ULL * 1024ULL;
        if (req.size == 0 || req.size > kMaxLinearAllocation) {
            response.status = -EINVAL;
        } else {
            uint64_t stride = 0, offset = 0, size = 0, modifier = 0;
            uint32_t fourcc = 0, modifierBacked = 0;
            fd = createUdmabuf(req.size, &stride, &offset, &size, &modifier, &fourcc,
                               &modifierBacked);
            if (fd >= 0) {
                response.status = 0;
                response.size = size;
            } else {
                response.status = fd;
                fd = -1;
            }
        }
    } else if (op == kAllocOpDestroy &&
               received >= static_cast<ssize_t>(sizeof(AllocatorRequestHandle))) {
        AllocatorRequestHandle req{};
        std::memcpy(&req, request, sizeof(req));
        destroyAllocation(req.handle);
        response.status = 0;
    } else {
        response.status = -EINVAL;
    }

    if (fd >= 0) {
        if (!sendResponse(sock, response, fd)) {
            logLine("send response failed: %s", strerror(errno));
        }
        close(fd);
    } else {
        if (!sendResponse(sock, response, -1)) {
            logLine("send response failed: %s", strerror(errno));
        }
    }
}

}  // namespace

int main(int argc, char** argv) {
    std::string socketPath = "/tmp/droidlayer-alloc.sock";
    std::string renderNode;
    std::string gpu;
    if (const char* env = std::getenv("DROIDLAYER_GPU"); env && env[0] != 0) {
        gpu = env;
    }
    for (int i = 1; i < argc; i++) {
        if (std::strcmp(argv[i], "--socket") == 0 && i + 1 < argc) {
            socketPath = argv[++i];
        } else if (std::strcmp(argv[i], "--render-node") == 0 && i + 1 < argc) {
            renderNode = argv[++i];
        } else if (std::strcmp(argv[i], "--gpu") == 0 && i + 1 < argc) {
            gpu = argv[++i];
        } else if (std::strcmp(argv[i], "--help") == 0) {
            printf("usage: droidlayer-gpu-allocator --socket PATH [--render-node PATH] [--gpu PCI]\n");
            return 0;
        } else {
            logLine("unknown argument %s", argv[i]);
            return 2;
        }
    }
    signal(SIGPIPE, SIG_IGN);
    if (!initVulkan(renderNode, gpu)) return 1;

    unlink(socketPath.c_str());
    int listener = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    if (listener < 0) {
        logLine("socket: %s", strerror(errno));
        return 1;
    }
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    if (socketPath.size() >= sizeof(addr.sun_path)) {
        logLine("socket path too long");
        return 1;
    }
    std::strncpy(addr.sun_path, socketPath.c_str(), sizeof(addr.sun_path) - 1);
    if (bind(listener, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0 ||
        listen(listener, 16) != 0) {
        logLine("bind/listen %s: %s", socketPath.c_str(), strerror(errno));
        return 1;
    }
    chmod(socketPath.c_str(), 0666);
    logLine("listening on %s", socketPath.c_str());

    for (;;) {
        int client = accept4(listener, nullptr, nullptr, SOCK_CLOEXEC);
        if (client < 0) {
            if (errno == EINTR) continue;
            if (errno == EMFILE || errno == ENFILE) {
                usleep(1000);
                continue;
            }
            logLine("accept: %s", strerror(errno));
            continue;
        }
        serveConnection(client);
        close(client);
    }
}
