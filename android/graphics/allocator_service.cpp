// Host-backed graphics allocator service implementing
// android.hardware.graphics.allocator.IAllocator/default AIDL V3.
//
// Buffers are real memfd allocations with standard gralloc metadata encoded
// into a trailing shared metadata page. No SurfaceFlinger/DisplayManager state
// is emulated here; this is the allocator/mapper memory provider only.
#include "common.h"
#include "native_handle_aidl.h"

#include <aidl/android/hardware/common/NativeHandle.h>
#include <aidl/android/hardware/graphics/allocator/AllocationError.h>
#include <aidl/android/hardware/graphics/allocator/AllocationResult.h>
#include <aidl/android/hardware/graphics/allocator/BnAllocator.h>
#include <aidl/android/hardware/graphics/allocator/BufferDescriptorInfo.h>
#include <aidl/android/hardware/graphics/common/BlendMode.h>
#include <aidl/android/hardware/graphics/common/BufferUsage.h>
#include <aidl/android/hardware/graphics/common/ChromaSiting.h>
#include <aidl/android/hardware/graphics/common/Compression.h>
#include <aidl/android/hardware/graphics/common/Dataspace.h>
#include <aidl/android/hardware/graphics/common/ExtendableType.h>
#include <aidl/android/hardware/graphics/common/Interlaced.h>
#include <aidl/android/hardware/graphics/common/PixelFormat.h>
#include <aidl/android/hardware/graphics/common/PlaneLayout.h>
#include <aidl/android/hardware/graphics/common/PlaneLayoutComponent.h>
#include <aidl/android/hardware/graphics/common/PlaneLayoutComponentType.h>
#include <aidl/android/hardware/graphics/common/Rect.h>
#include <aidl/android/hardware/graphics/common/StandardMetadataType.h>
#include <android/hardware/graphics/mapper/utils/IMapperMetadataTypes.h>
#include <android/binder_ibinder.h>
#include <android/binder_manager.h>
#include <android/binder_process.h>
#include <linux/memfd.h>
#include <sys/mman.h>
#include <sys/random.h>
#include <unistd.h>

#include <cerrno>
#include <chrono>
#include <cstdio>
#include <cstring>
#include <limits>
#include <string>
#include <thread>
#include <vector>

namespace {

using namespace aidl::android::hardware::graphics;
using ::aidl::android::hardware::common::NativeHandle;
using ::aidl::android::hardware::graphics::allocator::AllocationError;
using ::aidl::android::hardware::graphics::allocator::AllocationResult;
using ::aidl::android::hardware::graphics::allocator::BufferDescriptorInfo;
using ::aidl::android::hardware::graphics::common::BlendMode;
using ::aidl::android::hardware::graphics::common::BufferUsage;
using ::aidl::android::hardware::graphics::common::Dataspace;
using ::aidl::android::hardware::graphics::common::ExtendableType;
using ::aidl::android::hardware::graphics::common::PixelFormat;
using ::aidl::android::hardware::graphics::common::PlaneLayout;
using ::aidl::android::hardware::graphics::common::PlaneLayoutComponent;
using ::aidl::android::hardware::graphics::common::PlaneLayoutComponentType;
using ::aidl::android::hardware::graphics::common::StandardMetadataType;
using namespace droidlayer::graphics;
using namespace android::hardware::graphics::mapper;

constexpr const char* kStandardMetadataName =
        "android.hardware.graphics.common.StandardMetadataType";
constexpr const char* kComponentTypeName =
        "android.hardware.graphics.common.PlaneLayoutComponentType";
constexpr const char* kCompressionName = "android.hardware.graphics.common.Compression";
constexpr const char* kInterlacedName = "android.hardware.graphics.common.Interlaced";
constexpr const char* kChromaSitingName = "android.hardware.graphics.common.ChromaSiting";

// HAL_PIXEL_FORMAT_YV12 / AHARDWAREBUFFER_FORMAT_YV12 / DRM_FORMAT_YVU420.
constexpr uint32_t kDrmFormatYvu420 = 0x32315659;
constexpr uint32_t kYv12PlaneStrideAlign = 256;

int bytesPerPixel(PixelFormat format) {
    switch (format) {
        case PixelFormat::RGBA_8888:
        case PixelFormat::RGBX_8888:
        case PixelFormat::BGRA_8888:
        case PixelFormat::RGBA_1010102:
        case PixelFormat::BGRA_1010102:
        case PixelFormat::BGRX_1010102:
            return 4;
        case PixelFormat::RGB_565:
        case PixelFormat::RAW16:
        case PixelFormat::Y16:
        case PixelFormat::R_16_UINT:
        case PixelFormat::DEPTH_16:
            return 2;
        case PixelFormat::RGB_888:
            return 3;
        case PixelFormat::RGBA_FP16:
        case PixelFormat::DEPTH_32F:
            return 8;
        case PixelFormat::BLOB:
        case PixelFormat::R_8:
        case PixelFormat::Y8:
        case PixelFormat::YV12:
            return 1;
        case PixelFormat::IMPLEMENTATION_DEFINED:
            return 4;
        default:
            return 0;
    }
}

bool formatSupported(PixelFormat format) {
    switch (format) {
        case PixelFormat::RGBA_8888:
        case PixelFormat::RGBX_8888:
        case PixelFormat::BGRA_8888:
        case PixelFormat::RGB_565:
        case PixelFormat::RGB_888:
        case PixelFormat::RGBA_FP16:
        case PixelFormat::RGBA_1010102:
        case PixelFormat::BGRA_1010102:
        case PixelFormat::BGRX_1010102:
        case PixelFormat::BLOB:
        case PixelFormat::IMPLEMENTATION_DEFINED:
        case PixelFormat::RAW16:
        case PixelFormat::Y8:
        case PixelFormat::Y16:
        case PixelFormat::R_8:
        case PixelFormat::R_16_UINT:
        case PixelFormat::DEPTH_16:
        case PixelFormat::DEPTH_32F:
        case PixelFormat::YV12:
            return true;
        default:
            return false;
    }
}

std::string descriptorName(const BufferDescriptorInfo& desc) {
    size_t len = 0;
    while (len < desc.name.size() && desc.name[len] != 0) len++;
    return std::string(reinterpret_cast<const char*>(desc.name.data()), len);
}

uint32_t makeFourcc(PixelFormat format) {
    switch (format) {
        case PixelFormat::RGBA_8888:
            return 0x41424752;  // 'RGBA' little endian style; debug metadata only
        case PixelFormat::RGBX_8888:
            return 0x58424752;
        case PixelFormat::BGRA_8888:
            return 0x41424742;
        case PixelFormat::RGB_565:
            return 0x50424752;
        case PixelFormat::YV12:
            return kDrmFormatYvu420;
        default:
            return 0;
    }
}

uint32_t hostAhbFormat(PixelFormat format) {
    switch (format) {
        case PixelFormat::RGBA_8888:
            return 1;  // AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM
        case PixelFormat::RGBX_8888:
            return 2;  // AHARDWAREBUFFER_FORMAT_R8G8B8X8_UNORM
        case PixelFormat::RGB_565:
            return 4;  // AHARDWAREBUFFER_FORMAT_R5G6B5_UNORM
        case PixelFormat::BGRA_8888:
            return 5;  // AHARDWAREBUFFER_FORMAT_B8G8R8A8_UNORM
        case PixelFormat::IMPLEMENTATION_DEFINED:
            return 1;  // Resolve to the native renderable RGBA format.
        case PixelFormat::RGBA_FP16:
            return 22;  // AHARDWAREBUFFER_FORMAT_R16G16B16A16_FLOAT
        case PixelFormat::RGBA_1010102:
            return 43;  // AHARDWAREBUFFER_FORMAT_R10G10B10A2_UNORM
        case PixelFormat::YV12:
            return kDrmFormatYvu420;  // AHARDWAREBUFFER_FORMAT_YV12
        default:
            return 0;
    }
}

uint32_t bytesPerHostAhbFormat(uint32_t ahbFormat) {
    switch (ahbFormat) {
        case 4:
            return 2;
        case 1:
        case 2:
        case 5:
        case 43:
            return 4;
        case 22:
            return 8;
        default:
            return 0;
    }
}

struct Yv12Layout {
    uint32_t lumaStride = 0;
    uint32_t chromaStride = 0;
    uint32_t chromaHeight = 0;
    uint64_t lumaSize = 0;
    uint64_t chromaSize = 0;
    uint64_t totalSize = 0;
};

// Android YV12 is planar Y, Cr, Cb with no height alignment. Aligning the
// luma stride to 256 keeps both chroma strides (half the luma stride) on the
// host GPU's 128-byte linear pitch boundary.
Yv12Layout yv12Layout(uint32_t width, uint32_t height) {
    Yv12Layout layout;
    layout.lumaStride = static_cast<uint32_t>(alignUp(width, kYv12PlaneStrideAlign));
    layout.chromaStride = layout.lumaStride / 2;
    layout.chromaHeight = (height + 1) / 2;
    layout.lumaSize = static_cast<uint64_t>(layout.lumaStride) * height;
    layout.chromaSize = static_cast<uint64_t>(layout.chromaStride) * layout.chromaHeight;
    layout.totalSize = layout.lumaSize + 2 * layout.chromaSize;
    return layout;
}

uint64_t configuredDrmModifier() {
    const char* env = std::getenv("DROIDLAYER_GFX_DRM_MODIFIER");
    if (!env || env[0] == '\0') return 0;
    char* end = nullptr;
    errno = 0;
    unsigned long long value = std::strtoull(env, &end, 0);
    if (errno != 0 || !end || *end != '\0') return 0;
    return static_cast<uint64_t>(value);
}

uint64_t chooseDrmModifier(PixelFormat format, uint64_t usage) {
    const bool cpuAccessible = (usage & 0xffULL) != 0;
    if (cpuAccessible || format == PixelFormat::BLOB || format == PixelFormat::YV12) return 0;
    return configuredDrmModifier();
}

void destroyHostColorBuffer(uint32_t handle) {
    if (handle == 0) return;
    AllocatorRequestHandle request;
    request.op = kAllocOpDestroy;
    request.handle = handle;
    AllocatorResponse response;
    (void)allocatorRequest(&request, sizeof(request), &response, nullptr);
}

uint64_t randomBufferId() {
    uint64_t id = 0;
    if (getrandom(&id, sizeof(id), 0) != static_cast<ssize_t>(sizeof(id)) || id == 0) {
        static uint64_t counter = 1;
        id = (static_cast<uint64_t>(getpid()) << 32) | (counter++);
    }
    return id;
}

template <StandardMetadataType T>
void writeSlot(SharedMetadataPage* page, uint8_t* pageBytes,
               const typename StandardMetadata<T>::value_type& value) {
    const size_t slot = static_cast<size_t>(T);
    int32_t required = StandardMetadata<T>::value::encode(value, nullptr, 0);
    if (required <= 0 || required > static_cast<int32_t>(kMetadataSlotSize)) {
        page->slotLength[slot] = 0;
        return;
    }
    uint8_t* dest = pageBytes + kMetadataSlotsOffset + slot * kMetadataSlotSize;
    int32_t written = StandardMetadata<T>::value::encode(value, dest, kMetadataSlotSize);
    page->slotLength[slot] =
            (written > 0 && written <= static_cast<int32_t>(kMetadataSlotSize))
                    ? static_cast<uint32_t>(written)
                    : 0;
}

ExtendableType planeComponent(PlaneLayoutComponentType type, int64_t offsetBits) {
    (void)offsetBits;
    ExtendableType t;
    t.name = kComponentTypeName;
    t.value = static_cast<int64_t>(type);
    return t;
}

PlaneLayoutComponent makeComponent(PlaneLayoutComponentType type, int64_t offsetBits,
                                   int64_t sizeBits) {
    PlaneLayoutComponent component;
    component.type = planeComponent(type, offsetBits);
    component.offsetInBits = offsetBits;
    component.sizeInBits = sizeBits;
    return component;
}

std::vector<PlaneLayout> makePlaneLayouts(const BufferDescriptorInfo& desc, int bpp,
                                          uint32_t strideBytes, uint64_t planeSize) {
    if (desc.format == PixelFormat::YV12) {
        const Yv12Layout yuv = yv12Layout(desc.width, desc.height);
        const uint32_t chromaWidth = (desc.width + 1) / 2;
        auto plane = [](uint64_t offset, uint64_t size, uint32_t width, uint32_t height,
                        uint32_t stride, int64_t hSub, int64_t vSub,
                        PlaneLayoutComponentType component) {
            PlaneLayout layout;
            layout.offsetInBytes = offset;
            layout.sampleIncrementInBits = 8;
            layout.strideInBytes = stride;
            layout.widthInSamples = width;
            layout.heightInSamples = height;
            layout.totalSizeInBytes = static_cast<int64_t>(size);
            layout.horizontalSubsampling = hSub;
            layout.verticalSubsampling = vSub;
            layout.components.push_back(makeComponent(component, 0, 8));
            return layout;
        };
        // Android YV12 stores the Cr (V) plane before the Cb (U) plane.
        return {
                plane(0, yuv.lumaSize, desc.width, desc.height, yuv.lumaStride, 1, 1,
                      PlaneLayoutComponentType::Y),
                plane(yuv.lumaSize, yuv.chromaSize, chromaWidth, yuv.chromaHeight,
                      yuv.chromaStride, 2, 2, PlaneLayoutComponentType::CR),
                plane(yuv.lumaSize + yuv.chromaSize, yuv.chromaSize, chromaWidth,
                      yuv.chromaHeight, yuv.chromaStride, 2, 2, PlaneLayoutComponentType::CB),
        };
    }
    PlaneLayout layout;
    layout.offsetInBytes = 0;
    layout.sampleIncrementInBits = static_cast<int64_t>(bpp) * 8;
    layout.strideInBytes = strideBytes;
    layout.widthInSamples = desc.width;
    layout.heightInSamples = desc.height;
    layout.totalSizeInBytes = static_cast<int64_t>(planeSize);
    layout.horizontalSubsampling = 1;
    layout.verticalSubsampling = 1;

    const int64_t bits = static_cast<int64_t>(bpp) * 8;
    switch (desc.format) {
        case PixelFormat::RGBA_8888:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 8, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 16, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::A, 24, 8));
            break;
        case PixelFormat::RGBX_8888:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 8, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 16, 8));
            break;
        case PixelFormat::BGRA_8888:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 0, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 8, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 16, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::A, 24, 8));
            break;
        case PixelFormat::IMPLEMENTATION_DEFINED:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 8, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 16, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::A, 24, 8));
            break;
        case PixelFormat::RGB_565:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 5));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 5, 6));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 11, 5));
            break;
        case PixelFormat::RGB_888:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 8, 8));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 16, 8));
            break;
        case PixelFormat::RGBA_FP16:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 16));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 16, 16));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 32, 16));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::A, 48, 16));
            break;
        case PixelFormat::RGBA_1010102:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 10));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::G, 10, 10));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::B, 20, 10));
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::A, 30, 2));
            break;
        case PixelFormat::BLOB:
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::RAW, 0, 8));
            break;
        default:
            // Generic single-plane channel; enough for bytesPerPixel/stride
            // resolution and for formats without a specialized layout.
            (void)bits;
            layout.components.push_back(makeComponent(PlaneLayoutComponentType::R, 0, 8));
            break;
    }
    return {layout};
}

class AllocatorService final : public aidl::android::hardware::graphics::allocator::BnAllocator {
public:
    ::ndk::ScopedAStatus allocate(const std::vector<uint8_t>& in_descriptor, int32_t in_count,
                                  AllocationResult* _aidl_return) override {
        (void)in_descriptor;
        (void)in_count;
        if (_aidl_return) *_aidl_return = AllocationResult{};
        return serviceError(AllocationError::UNSUPPORTED);
    }

    ::ndk::ScopedAStatus allocate2(const BufferDescriptorInfo& in_descriptor, int32_t in_count,
                                   AllocationResult* _aidl_return) override {
        if (!_aidl_return) return badDescriptor();
        *_aidl_return = AllocationResult{};
        if (!isDescriptorSupported(in_descriptor) || in_count <= 0 || in_count > 64) {
            return badDescriptor();
        }

        const int bpp = bytesPerPixel(in_descriptor.format);
        const uint64_t width = static_cast<uint64_t>(in_descriptor.width);
        const uint64_t height = static_cast<uint64_t>(in_descriptor.height);
        const uint64_t layerCount = static_cast<uint64_t>(in_descriptor.layerCount);
        const uint64_t usage = static_cast<uint64_t>(in_descriptor.usage);
        const uint64_t reservedSize = static_cast<uint64_t>(in_descriptor.reservedSize);
        const std::string name = descriptorName(in_descriptor);

        const uint32_t ahbFormat = hostAhbFormat(in_descriptor.format);
        const bool useHostGpu = ahbFormat != 0;
        const uint64_t drmModifier = useHostGpu ? chooseDrmModifier(in_descriptor.format, usage) : 0;

        uint64_t fallbackStrideBytes = 0;
        uint64_t fallbackPlaneSize = 0;
        uint64_t fallbackAllocationSize = 0;
        uint64_t fallbackDataSize = 0;
        if (!useHostGpu) {
            fallbackStrideBytes = alignUp(width * static_cast<uint64_t>(bpp), 64);
            if (fallbackStrideBytes == 0 || fallbackStrideBytes > UINT32_MAX) return badDescriptor();
            if (height > UINT64_MAX / fallbackStrideBytes) return badDescriptor();
            fallbackPlaneSize = fallbackStrideBytes * height;
            if (layerCount > UINT64_MAX / fallbackPlaneSize) return badDescriptor();
            fallbackAllocationSize = fallbackPlaneSize * layerCount;
            if (reservedSize > UINT64_MAX - fallbackAllocationSize) return badDescriptor();
            fallbackDataSize = fallbackAllocationSize + reservedSize;
            if (fallbackDataSize == 0) fallbackDataSize = 1;
            if (fallbackDataSize > static_cast<uint64_t>(std::numeric_limits<off_t>::max())) {
                return badDescriptor();
            }
        }

        auto makeMetadataFd = [&](uint32_t outWidth, uint32_t outHeight, uint32_t strideBytes,
                                  uint32_t resolvedFormat, uint32_t fourcc, uint64_t modifier,
                                  bool drmModifierBacked, uint64_t offset, uint64_t allocationSize,
                                  uint64_t reservedOffset, uint64_t reservedSizeValue,
                                  uint64_t bufferId, uint32_t strideElements,
                                  uint64_t planeSize) -> int {
            int metaFd = memfd_create("droidlayer-gfx-meta", MFD_CLOEXEC);
            if (metaFd < 0) return -1;
            if (ftruncate(metaFd, static_cast<off_t>(kMetadataPageSize)) != 0) {
                close(metaFd);
                return -1;
            }
            void* mapped = mmap(nullptr, kMetadataPageSize, PROT_READ | PROT_WRITE, MAP_SHARED,
                                metaFd, 0);
            if (mapped == MAP_FAILED) {
                close(metaFd);
                return -1;
            }
            auto* bytes = static_cast<uint8_t*>(mapped);
            auto* page = reinterpret_cast<SharedMetadataPage*>(bytes);
            memset(page, 0, sizeof(SharedMetadataPage));
            page->magic = kMetadataPageMagic;
            page->version = kMetadataPageVersion;
            page->importRefCount = 0;
            page->width = outWidth;
            page->height = outHeight;
            page->stride = strideBytes;
            page->layerCount = static_cast<uint32_t>(layerCount);
            page->format = resolvedFormat;
            page->bufferId = bufferId;
            page->usage = usage;
            page->allocationSize = allocationSize;
            page->reservedOffset = reservedOffset;
            page->reservedSize = reservedSizeValue;
            page->drmFourcc = fourcc;
            page->drmModifierBacked = drmModifierBacked ? 1 : 0;
            page->drmModifier = modifier;
            page->drmOffset = offset;

            writeSlot<StandardMetadataType::BUFFER_ID>(page, bytes, bufferId);
            writeSlot<StandardMetadataType::NAME>(page, bytes, name);
            writeSlot<StandardMetadataType::WIDTH>(page, bytes, static_cast<uint64_t>(outWidth));
            writeSlot<StandardMetadataType::HEIGHT>(page, bytes, static_cast<uint64_t>(outHeight));
            writeSlot<StandardMetadataType::LAYER_COUNT>(page, bytes, layerCount);
            writeSlot<StandardMetadataType::PIXEL_FORMAT_REQUESTED>(page, bytes, in_descriptor.format);
            writeSlot<StandardMetadataType::PIXEL_FORMAT_FOURCC>(page, bytes, fourcc);
            writeSlot<StandardMetadataType::PIXEL_FORMAT_MODIFIER>(page, bytes, modifier);
            writeSlot<StandardMetadataType::USAGE>(page, bytes, in_descriptor.usage);
            writeSlot<StandardMetadataType::ALLOCATION_SIZE>(page, bytes, allocationSize);
            writeSlot<StandardMetadataType::PROTECTED_CONTENT>(page, bytes,
                                                               static_cast<uint64_t>(0));
            ExtendableType compression;
            compression.name = kCompressionName;
            compression.value = 0;  // Compression::NONE
            writeSlot<StandardMetadataType::COMPRESSION>(page, bytes, compression);
            ExtendableType interlaced;
            interlaced.name = kInterlacedName;
            interlaced.value = 0;  // Interlaced::NONE
            writeSlot<StandardMetadataType::INTERLACED>(page, bytes, interlaced);
            ExtendableType chromaSiting;
            chromaSiting.name = kChromaSitingName;
            chromaSiting.value = 0;  // ChromaSiting::NONE
            writeSlot<StandardMetadataType::CHROMA_SITING>(page, bytes, chromaSiting);
            writeSlot<StandardMetadataType::PLANE_LAYOUTS>(
                    page, bytes,
                    makePlaneLayouts(in_descriptor, bpp, strideBytes, planeSize));
            using ::aidl::android::hardware::graphics::common::Rect;
            std::vector<Rect> crop = {
                    Rect{0, 0, in_descriptor.width, in_descriptor.height}};
            writeSlot<StandardMetadataType::CROP>(page, bytes, crop);
            writeSlot<StandardMetadataType::DATASPACE>(page, bytes, Dataspace::UNKNOWN);
            writeSlot<StandardMetadataType::BLEND_MODE>(page, bytes, BlendMode::INVALID);
            writeSlot<StandardMetadataType::SMPTE2086>(
                    page, bytes,
                    std::optional<::aidl::android::hardware::graphics::common::Smpte2086>{});
            writeSlot<StandardMetadataType::CTA861_3>(
                    page, bytes,
                    std::optional<::aidl::android::hardware::graphics::common::Cta861_3>{});
            writeSlot<StandardMetadataType::SMPTE2094_40>(
                    page, bytes, std::optional<std::vector<uint8_t>>{});
            writeSlot<StandardMetadataType::SMPTE2094_10>(
                    page, bytes, std::optional<std::vector<uint8_t>>{});
            writeSlot<StandardMetadataType::STRIDE>(page, bytes, strideElements);
            writeSlot<StandardMetadataType::SMPTE2094_50>(
                    page, bytes, std::optional<std::vector<uint8_t>>{});
            munmap(mapped, kMetadataPageSize);
            return metaFd;
        };

        _aidl_return->buffers.reserve(static_cast<size_t>(in_count));

        for (int32_t i = 0; i < in_count; i++) {
            const uint64_t bufferId = randomBufferId();
            int bufferFd = -1;
            int metaFd = -1;
            uint32_t hostHandle = 0;
            uint32_t resolvedFormat = ahbFormat;
            uint32_t fourcc = 0;
            uint64_t strideBytes = 0;
            uint64_t offset = 0;
            uint64_t allocationSize = 0;
            uint64_t reservedOffset = 0;
            uint64_t reservedSizeValue = 0;
            uint64_t planeSize = 0;
            uint64_t modifier = 0;
            bool drmModifierBacked = false;

            if (useHostGpu) {
                AllocatorRequestCreate request;
                request.op = kAllocOpCreate;
                request.width = in_descriptor.width;
                request.height = in_descriptor.height;
                request.ahbFormat = ahbFormat;
                request.drmModifier = drmModifier;
                AllocatorResponse response;
                int outFd = -1;
                if (allocatorRequest(&request, sizeof(request), &response, &outFd) != 0 ||
                    outFd < 0) {
                    return serviceError(AllocationError::NO_RESOURCES);
                }
                if (response.width == 0 || response.height == 0 ||
                    response.width != static_cast<uint32_t>(in_descriptor.width) ||
                    response.height != static_cast<uint32_t>(in_descriptor.height) ||
                    response.stride == 0 || response.size == 0 || response.handle == 0) {
                    close(outFd);
                    destroyHostColorBuffer(response.handle);
                    return serviceError(AllocationError::NO_RESOURCES);
                }
                if (in_descriptor.format == PixelFormat::YV12) {
                    const Yv12Layout layout = yv12Layout(in_descriptor.width, in_descriptor.height);
                    if (response.ahbFormat != kDrmFormatYvu420 ||
                        response.drmFourcc != kDrmFormatYvu420 ||
                        response.stride != layout.lumaStride || response.offset != 0 ||
                        response.size < layout.totalSize) {
                        close(outFd);
                        destroyHostColorBuffer(response.handle);
                        return serviceError(AllocationError::NO_RESOURCES);
                    }
                    bufferFd = outFd;
                    hostHandle = response.handle;
                    resolvedFormat = response.ahbFormat;
                    fourcc = response.drmFourcc;
                    strideBytes = response.stride;
                    offset = response.offset;
                    allocationSize = response.size;
                    planeSize = layout.lumaSize;
                    reservedOffset = layout.totalSize;
                    reservedSizeValue = 0;
                    modifier = response.modifier;
                    drmModifierBacked = response.drmModifierBacked != 0;
                } else {
                    const uint32_t hostBpp = bytesPerHostAhbFormat(response.ahbFormat);
                    if (hostBpp == 0 || response.ahbFormat != ahbFormat ||
                        response.stride < response.width * hostBpp ||
                        response.stride % hostBpp != 0 ||
                        static_cast<uint64_t>(response.stride) * response.height > response.size) {
                        close(outFd);
                        destroyHostColorBuffer(response.handle);
                        return serviceError(AllocationError::NO_RESOURCES);
                    }
                    bufferFd = outFd;
                    hostHandle = response.handle;
                    resolvedFormat = response.ahbFormat;
                    fourcc = response.drmFourcc;
                    strideBytes = response.stride;
                    offset = response.offset;
                    allocationSize = response.size;
                    planeSize = strideBytes * response.height;
                    modifier = response.modifier;
                    drmModifierBacked = response.drmModifierBacked != 0;
                }
            } else {
                bufferFd = memfd_create("droidlayer-gfx-buf", MFD_CLOEXEC);
                if (bufferFd < 0) return serviceError(AllocationError::NO_RESOURCES);
                if (ftruncate(bufferFd, static_cast<off_t>(fallbackDataSize)) != 0) {
                    close(bufferFd);
                    return serviceError(AllocationError::NO_RESOURCES);
                }
                resolvedFormat = static_cast<uint32_t>(in_descriptor.format);
                fourcc = makeFourcc(in_descriptor.format);
                strideBytes = fallbackStrideBytes;
                offset = 0;
                allocationSize = fallbackAllocationSize;
                reservedOffset = fallbackAllocationSize;
                reservedSizeValue = reservedSize;
                planeSize = fallbackPlaneSize;
                modifier = 0;
            }

            const uint32_t strideElements =
                    static_cast<uint32_t>(strideBytes / static_cast<uint64_t>(bpp));
            metaFd = makeMetadataFd(
                    in_descriptor.width, in_descriptor.height, static_cast<uint32_t>(strideBytes),
                    resolvedFormat, fourcc, modifier, drmModifierBacked, offset, allocationSize,
                    reservedOffset, reservedSizeValue, bufferId, strideElements, planeSize);
            if (metaFd < 0) {
                close(bufferFd);
                destroyHostColorBuffer(hostHandle);
                return serviceError(AllocationError::NO_RESOURCES);
            }

            int32_t ints[kCbNumInts] = {};
            fillCbHandleInts(ints, hostHandle, usage, offset, resolvedFormat, fourcc,
                             static_cast<uint32_t>(allocationSize),
                             static_cast<uint32_t>(allocationSize),
                             static_cast<uint32_t>(strideBytes));

            fprintf(stderr, "[alloc] host=%u id=%llu %ux%u fmt=%u fourcc=%08x mod=%016llx stride=%llu off=%llu size=%llu usage=%llu" "\n",
                    hostHandle, (unsigned long long)bufferId, in_descriptor.width, in_descriptor.height,
                    resolvedFormat, fourcc, (unsigned long long)modifier,
                    (unsigned long long)strideBytes, (unsigned long long)offset,
                    (unsigned long long)allocationSize, (unsigned long long)usage);
            fflush(stderr);
            _aidl_return->stride = strideElements;
            NativeHandle handle;
            handle.fds.emplace_back(bufferFd);
            handle.fds.emplace_back(metaFd);
            handle.ints.assign(ints, ints + kCbNumInts);
            _aidl_return->buffers.push_back(std::move(handle));
        }
        return ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus isSupported(const BufferDescriptorInfo& in_descriptor,
                                     bool* _aidl_return) override {
        if (!_aidl_return) return badDescriptor();
        *_aidl_return = isDescriptorSupported(in_descriptor);
        return ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getIMapperLibrarySuffix(std::string* _aidl_return) override {
        if (!_aidl_return) return badDescriptor();
        *_aidl_return = "droidlayer";
        return ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus isMultiViewSupported(const std::vector<BufferDescriptorInfo>& in_descriptor,
                                              int32_t in_baseViewIndex,
                                              bool* _aidl_return) override {
        (void)in_descriptor;
        (void)in_baseViewIndex;
        if (!_aidl_return) return badDescriptor();
        *_aidl_return = false;
        return ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus allocateMultiView(const std::vector<BufferDescriptorInfo>& in_descriptor,
                                            int32_t in_baseViewIndex,
                                            AllocationResult* _aidl_return) override {
        (void)in_descriptor;
        (void)in_baseViewIndex;
        if (_aidl_return) *_aidl_return = AllocationResult{};
        return serviceError(AllocationError::UNSUPPORTED);
    }

private:
    static ::ndk::ScopedAStatus badDescriptor() {
        return serviceError(AllocationError::BAD_DESCRIPTOR);
    }
    static ::ndk::ScopedAStatus serviceError(AllocationError error) {
        return ::ndk::ScopedAStatus::fromServiceSpecificError(static_cast<int32_t>(error));
    }
    static bool isDescriptorSupported(const BufferDescriptorInfo& desc) {
        if (desc.width <= 0 || desc.height <= 0 || desc.layerCount <= 0) return false;
        if (desc.reservedSize < 0) return false;
        if (!formatSupported(desc.format)) return false;
        if (desc.format == PixelFormat::BLOB && desc.height != 1 && desc.layerCount != 1) {
            // BLOB is a linear byte buffer; allow normal dimensions too but keep
            // allocation bounded.
        }
        const int bpp = bytesPerPixel(desc.format);
        if (bpp <= 0) return false;
        const uint64_t maxBytes = 1024ULL * 1024ULL * 1024ULL;
        const uint64_t width = static_cast<uint64_t>(desc.width);
        const uint64_t height = static_cast<uint64_t>(desc.height);
        if (width > maxBytes || height > maxBytes) return false;
        if (desc.format == PixelFormat::YV12) {
            if (desc.layerCount != 1 || desc.reservedSize != 0) return false;
            const Yv12Layout layout = yv12Layout(desc.width, desc.height);
            return layout.totalSize > 0 && layout.totalSize <= maxBytes;
        }
        const uint64_t strideBytes = alignUp(width * static_cast<uint64_t>(bpp), 64);
        if (strideBytes == 0 || height > maxBytes / strideBytes) return false;
        uint64_t total = strideBytes * height;
        if (static_cast<uint64_t>(desc.layerCount) > maxBytes / total) return false;
        total *= static_cast<uint64_t>(desc.layerCount);
        if (static_cast<uint64_t>(desc.reservedSize) > maxBytes - total) return false;
        return true;
    }
};

}  // namespace

int main() {
    ABinderProcess_setThreadPoolMaxThreadCount(0);
    auto service = ndk::SharedRefBase::make<AllocatorService>();
    const std::string name =
            std::string(aidl::android::hardware::graphics::allocator::IAllocator::descriptor) +
            "/default";
    binder_status_t status = STATUS_OK;
    for (int attempt = 0; attempt < 100; attempt++) {
        status = AServiceManager_addService(service->asBinder().get(), name.c_str());
        if (status == STATUS_OK) break;
        std::this_thread::sleep_for(std::chrono::milliseconds(100));
    }
    if (status != STATUS_OK) {
        fprintf(stderr, "allocator: failed to register %s: status=%d\n", name.c_str(), status);
        return 1;
    }
    fprintf(stderr, "allocator: registered %s (memfd-backed) mapper suffix=droidlayer\n",
            name.c_str());
    ABinderProcess_joinThreadPool();
    return 0;
}