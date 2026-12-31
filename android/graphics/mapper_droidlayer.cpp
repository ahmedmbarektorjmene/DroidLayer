// Stable-C AIMapperV5 implementation ("mapper.droidlayer.so") backing the
// host-backed allocator's gfxstream cb_handle_t buffers. The primary fd is a
// host-exported dma-buf; the optional second fd carries the shared metadata
// page and cross-process import refcount.
#include "common.h"
#include "native_handle_aidl.h"

#include <aidl/android/hardware/graphics/common/StandardMetadataType.h>
#include <android/hardware/graphics/mapper/utils/IMapperMetadataTypes.h>
#include <android/hardware/graphics/mapper/IMapper.h>
#include <cutils/native_handle.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#include <array>
#include <cerrno>
#include <cstdio>
#include <cstring>
#include <limits>
#include <map>
#include <mutex>
#include <string>
#include <vector>

namespace {

using namespace droidlayer::graphics;
using namespace android::hardware::graphics::mapper;
using ::aidl::android::hardware::graphics::common::StandardMetadataType;

constexpr const char* kStandardMetadataName =
        "android.hardware.graphics.common.StandardMetadataType";
constexpr int64_t kMaxStandardMetadataType = 24;

struct ImportedBuffer {
    int bufferFd = -1;
    int metadataFd = -1;
    uint8_t* bufferMapping = nullptr;
    size_t bufferMappingSize = 0;
    SharedMetadataPage* metadata = nullptr;
    bool locked = false;
};

std::mutex gMutex;
std::map<const native_handle_t*, ImportedBuffer> gBuffers;

bool isMutableStandardType(int64_t type) {
    switch (static_cast<StandardMetadataType>(type)) {
        case StandardMetadataType::CROP:
        case StandardMetadataType::DATASPACE:
        case StandardMetadataType::BLEND_MODE:
        case StandardMetadataType::SMPTE2086:
        case StandardMetadataType::CTA861_3:
        case StandardMetadataType::SMPTE2094_40:
        case StandardMetadataType::SMPTE2094_10:
        case StandardMetadataType::SMPTE2094_50:
            return true;
        default:
            return false;
    }
}

bool validateRawHandle(const native_handle_t* handle) {
    if (!isCbHandleValid(handle)) return false;
    if (handle->numFds != kCbNumFds || handle->numInts != kCbNumInts) return false;
    if (handle->data[0] < 0 || handle->data[1] < 0) return false;
    if (cbStride(handle) == 0 || cbBufferSize(handle) == 0) return false;
    return true;
}

bool ensureBufferMapped(ImportedBuffer& buf, buffer_handle_t handle) {
    if (buf.bufferMapping) return true;
    const uint64_t offset = cbMmapedOffset(handle);
    const uint64_t size = cbBufferSize(handle);
    if (size == 0 || offset > static_cast<uint64_t>(std::numeric_limits<size_t>::max()) - size) {
        return false;
    }
    const size_t total = static_cast<size_t>(offset + size);
    void* map = mmap(nullptr, total, PROT_READ | PROT_WRITE, MAP_SHARED, buf.bufferFd, 0);
    if (map == MAP_FAILED) return false;
    buf.bufferMapping = static_cast<uint8_t*>(map);
    buf.bufferMappingSize = total;
    return true;
}

ImportedBuffer* findBuffer(buffer_handle_t buffer) {
    auto it = gBuffers.find(buffer);
    if (it == gBuffers.end()) return nullptr;
    return &it->second;
}

void destroyHostColorBuffer(uint32_t handle) {
    if (handle == 0) return;
    AllocatorRequestHandle request;
    request.op = kAllocOpDestroy;
    request.handle = handle;
    AllocatorResponse response;
    (void)allocatorRequest(&request, sizeof(request), &response, nullptr);
}

AIMapper_Error importBufferImpl(const native_handle_t* handle,
                                buffer_handle_t* outBufferHandle) {
    if (!outBufferHandle) return AIMAPPER_ERROR_BAD_VALUE;
    *outBufferHandle = nullptr;
    if (!validateRawHandle(handle)) return AIMAPPER_ERROR_BAD_BUFFER;

    int dupBufferFd = fcntl(handle->data[0], F_DUPFD_CLOEXEC, 0);
    if (dupBufferFd < 0) return AIMAPPER_ERROR_NO_RESOURCES;
    int dupMetadataFd = fcntl(handle->data[1], F_DUPFD_CLOEXEC, 0);
    if (dupMetadataFd < 0) {
        close(dupBufferFd);
        return AIMAPPER_ERROR_NO_RESOURCES;
    }

    void* metadataMap = mmap(nullptr, kMetadataPageSize, PROT_READ | PROT_WRITE, MAP_SHARED,
                             dupMetadataFd, 0);
    if (metadataMap == MAP_FAILED) {
        close(dupMetadataFd);
        close(dupBufferFd);
        return AIMAPPER_ERROR_BAD_BUFFER;
    }
    auto* page = static_cast<SharedMetadataPage*>(metadataMap);
    if (page->magic != kMetadataPageMagic || page->version != kMetadataPageVersion ||
        page->width == 0 || page->height == 0 || page->stride == 0) {
        munmap(metadataMap, kMetadataPageSize);
        close(dupMetadataFd);
        close(dupBufferFd);
        return AIMAPPER_ERROR_BAD_BUFFER;
    }

    native_handle_t* out = native_handle_create(kCbNumFds, kCbNumInts);
    if (!out) {
        munmap(metadataMap, kMetadataPageSize);
        close(dupMetadataFd);
        close(dupBufferFd);
        return AIMAPPER_ERROR_NO_RESOURCES;
    }
    out->data[0] = dupBufferFd;
    out->data[1] = dupMetadataFd;
    std::memcpy(out->data + out->numFds, handle->data + handle->numFds,
                kCbNumInts * sizeof(int32_t));

    __atomic_add_fetch(&page->importRefCount, 1, __ATOMIC_ACQ_REL);
    {
        std::lock_guard<std::mutex> lock(gMutex);
        ImportedBuffer entry;
        entry.bufferFd = dupBufferFd;
        entry.metadataFd = dupMetadataFd;
        entry.metadata = page;
        gBuffers.emplace(out, entry);
    }
    *outBufferHandle = out;
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error freeBufferImpl(buffer_handle_t buffer) {
    uint32_t hostHandle = 0;
    bool shouldDestroy = false;
    {
        std::lock_guard<std::mutex> lock(gMutex);
        auto it = gBuffers.find(buffer);
        if (it == gBuffers.end()) return AIMAPPER_ERROR_BAD_BUFFER;
        ImportedBuffer& entry = it->second;
        hostHandle = cbHostHandle(buffer);
        if (entry.bufferMapping) {
            munmap(entry.bufferMapping, entry.bufferMappingSize);
        }
        if (entry.metadata) {
            const uint32_t remaining =
                    __atomic_sub_fetch(&entry.metadata->importRefCount, 1, __ATOMIC_ACQ_REL);
            shouldDestroy = remaining == 0;
            munmap(entry.metadata, kMetadataPageSize);
        }
        gBuffers.erase(it);
    }
    if (shouldDestroy) destroyHostColorBuffer(hostHandle);
    native_handle_t* mutableHandle = const_cast<native_handle_t*>(buffer);
    native_handle_close(mutableHandle);
    native_handle_delete(mutableHandle);
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error getTransportSizeImpl(buffer_handle_t buffer, uint32_t* outNumFds,
                                    uint32_t* outNumInts) {
    if (!outNumFds || !outNumInts) return AIMAPPER_ERROR_BAD_VALUE;
    std::lock_guard<std::mutex> lock(gMutex);
    if (!findBuffer(buffer)) return AIMAPPER_ERROR_BAD_BUFFER;
    *outNumFds = kCbNumFds;
    *outNumInts = kCbNumInts;
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error lockImpl(buffer_handle_t buffer, uint64_t cpuUsage, ARect accessRegion,
                        int acquireFence, void** outData) {
    if (acquireFence >= 0) close(acquireFence);
    if (!outData) return AIMAPPER_ERROR_BAD_VALUE;
    *outData = nullptr;
    if (cpuUsage == 0) return AIMAPPER_ERROR_BAD_VALUE;
    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf) return AIMAPPER_ERROR_BAD_BUFFER;
    if (!ensureBufferMapped(*buf, buffer)) return AIMAPPER_ERROR_BAD_BUFFER;
    const uint32_t width = buf->metadata->width;
    const uint32_t height = buf->metadata->height;
    const bool fullRegion = accessRegion.left == 0 && accessRegion.top == 0 &&
                            accessRegion.right == 0 && accessRegion.bottom == 0;
    if (!fullRegion) {
        if (accessRegion.left < 0 || accessRegion.top < 0 ||
            accessRegion.right <= accessRegion.left ||
            accessRegion.bottom <= accessRegion.top ||
            accessRegion.right > static_cast<int32_t>(width) ||
            accessRegion.bottom > static_cast<int32_t>(height)) {
            return AIMAPPER_ERROR_BAD_VALUE;
        }
    }
    const uint64_t offset = cbMmapedOffset(buffer);
    if (offset > buf->bufferMappingSize) return AIMAPPER_ERROR_BAD_BUFFER;
    *outData = buf->bufferMapping + offset;
    buf->locked = true;
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error unlockImpl(buffer_handle_t buffer, int* releaseFence) {
    if (releaseFence) *releaseFence = -1;
    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf) return AIMAPPER_ERROR_BAD_BUFFER;
    if (!buf->locked) return AIMAPPER_ERROR_BAD_BUFFER;
    buf->locked = false;
    if (releaseFence) *releaseFence = -1;
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error flushLockedBufferImpl(buffer_handle_t buffer) {
    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf) return AIMAPPER_ERROR_BAD_BUFFER;
    return buf->locked ? AIMAPPER_ERROR_NONE : AIMAPPER_ERROR_BAD_BUFFER;
}

AIMapper_Error rereadLockedBufferImpl(buffer_handle_t buffer) {
    return flushLockedBufferImpl(buffer);
}

bool isValidStandardType(int64_t type) {
    return type > 0 && type <= kMaxStandardMetadataType;
}

int32_t getStandardMetadataImpl(buffer_handle_t buffer, int64_t standardMetadataType,
                                void* destBuffer, size_t destBufferSize) {
    if (!isValidStandardType(standardMetadataType)) {
        return -AIMAPPER_ERROR_UNSUPPORTED;
    }
    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf || !buf->metadata) return -AIMAPPER_ERROR_BAD_BUFFER;
    const auto* page = buf->metadata;
    const size_t slot = static_cast<size_t>(standardMetadataType);
    const uint32_t len = page->slotLength[slot];
    if (len == 0) return 0;
    if (len > kMetadataSlotSize) return -AIMAPPER_ERROR_BAD_VALUE;
    if (!destBuffer || destBufferSize < len) return static_cast<int32_t>(len);
    const uint8_t* src = reinterpret_cast<const uint8_t*>(page) + kMetadataSlotsOffset +
                         slot * kMetadataSlotSize;
    memcpy(destBuffer, src, len);
    return static_cast<int32_t>(len);
}

int32_t getMetadataImpl(buffer_handle_t buffer, AIMapper_MetadataType metadataType,
                        void* destBuffer, size_t destBufferSize) {
    if (!metadataType.name || strcmp(metadataType.name, kStandardMetadataName) != 0) {
        return -AIMAPPER_ERROR_UNSUPPORTED;
    }
    return getStandardMetadataImpl(buffer, metadataType.value, destBuffer, destBufferSize);
}

AIMapper_Error setStandardMetadataImpl(buffer_handle_t buffer, int64_t standardMetadataType,
                                       const void* metadata, size_t metadataSize) {
    if (!isValidStandardType(standardMetadataType)) {
        return AIMAPPER_ERROR_UNSUPPORTED;
    }
    const auto type = static_cast<StandardMetadataType>(standardMetadataType);
    if (!isMutableStandardType(standardMetadataType)) return AIMAPPER_ERROR_BAD_VALUE;
    if (metadataSize > kMetadataSlotSize) return AIMAPPER_ERROR_BAD_VALUE;
    if (metadataSize > 0 && !metadata) return AIMAPPER_ERROR_BAD_VALUE;

    AIMapper_Error validation = applyStandardMetadata(
            type, metadata ? metadata : "", metadataSize,
            []<StandardMetadataType T>(auto) { return AIMAPPER_ERROR_NONE; });
    if (validation != AIMAPPER_ERROR_NONE) return validation;

    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf || !buf->metadata) return AIMAPPER_ERROR_BAD_BUFFER;
    auto* page = buf->metadata;
    const size_t slot = static_cast<size_t>(standardMetadataType);
    uint8_t* dest = reinterpret_cast<uint8_t*>(page) + kMetadataSlotsOffset +
                    slot * kMetadataSlotSize;
    if (metadataSize > 0) memcpy(dest, metadata, metadataSize);
    __atomic_store_n(&page->slotLength[slot], static_cast<uint32_t>(metadataSize),
                     __ATOMIC_RELEASE);
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error setMetadataImpl(buffer_handle_t buffer, AIMapper_MetadataType metadataType,
                               const void* metadata, size_t metadataSize) {
    if (!metadataType.name || strcmp(metadataType.name, kStandardMetadataName) != 0) {
        return AIMAPPER_ERROR_UNSUPPORTED;
    }
    return setStandardMetadataImpl(buffer, metadataType.value, metadata, metadataSize);
}

const AIMapper_MetadataTypeDescription* gDescriptions = [] {
    static AIMapper_MetadataTypeDescription descriptions[24];
    static constexpr const char* kName = kStandardMetadataName;
    for (int i = 1; i <= static_cast<int>(kMaxStandardMetadataType); i++) {
        auto& desc = descriptions[i - 1];
        desc = {};
        desc.metadataType.name = kName;
        desc.metadataType.value = i;
        desc.description = nullptr;
        desc.isGettable = true;
        desc.isSettable = isMutableStandardType(i);
    }
    return descriptions;
}();

AIMapper_Error listSupportedMetadataTypesImpl(
        const AIMapper_MetadataTypeDescription** outDescriptionList,
        size_t* outNumberOfDescriptions) {
    if (!outDescriptionList || !outNumberOfDescriptions) return AIMAPPER_ERROR_BAD_VALUE;
    *outDescriptionList = gDescriptions;
    *outNumberOfDescriptions = 24;
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error dumpBufferImpl(buffer_handle_t buffer,
                              AIMapper_DumpBufferCallback dumpBufferCallback, void* context) {
    if (!dumpBufferCallback) return AIMAPPER_ERROR_BAD_VALUE;
    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf || !buf->metadata) return AIMAPPER_ERROR_BAD_BUFFER;
    const auto* page = buf->metadata;
    for (size_t type = 1; type <= static_cast<size_t>(kMaxStandardMetadataType); type++) {
        const uint32_t len = page->slotLength[type];
        if (len == 0 || len > kMetadataSlotSize) continue;
        const uint8_t* data = reinterpret_cast<const uint8_t*>(page) + kMetadataSlotsOffset +
                              type * kMetadataSlotSize;
        AIMapper_MetadataType mt{kStandardMetadataName, static_cast<int64_t>(type)};
        dumpBufferCallback(context, mt, data, len);
    }
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error dumpAllBuffersImpl(AIMapper_BeginDumpBufferCallback beginDumpCallback,
                                  AIMapper_DumpBufferCallback dumpBufferCallback,
                                  void* context) {
    if (!beginDumpCallback || !dumpBufferCallback) return AIMAPPER_ERROR_BAD_VALUE;
    std::vector<buffer_handle_t> keys;
    {
        std::lock_guard<std::mutex> lock(gMutex);
        for (const auto& [handle, entry] : gBuffers) {
            (void)entry;
            keys.push_back(handle);
        }
    }
    for (auto handle : keys) {
        beginDumpCallback(context);
        AIMapper_Error err = dumpBufferImpl(handle, dumpBufferCallback, context);
        if (err == AIMAPPER_ERROR_BAD_BUFFER) continue;
        if (err != AIMAPPER_ERROR_NONE) return err;
    }
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error getReservedRegionImpl(buffer_handle_t buffer, void** outReservedRegion,
                                     uint64_t* outReservedSize) {
    if (!outReservedRegion || !outReservedSize) return AIMAPPER_ERROR_BAD_VALUE;
    *outReservedRegion = nullptr;
    *outReservedSize = 0;
    std::lock_guard<std::mutex> lock(gMutex);
    ImportedBuffer* buf = findBuffer(buffer);
    if (!buf || !buf->metadata) return AIMAPPER_ERROR_BAD_BUFFER;
    if (!ensureBufferMapped(*buf, buffer)) return AIMAPPER_ERROR_BAD_BUFFER;
    const uint64_t offset = cbMmapedOffset(buffer);
    const uint64_t reservedOffset = buf->metadata->reservedOffset;
    const uint64_t reservedSize = buf->metadata->reservedSize;
    if (offset > buf->bufferMappingSize ||
        reservedOffset > buf->bufferMappingSize - offset ||
        reservedSize > buf->bufferMappingSize - offset - reservedOffset) {
        return AIMAPPER_ERROR_BAD_BUFFER;
    }
    *outReservedRegion = buf->bufferMapping + offset + reservedOffset;
    *outReservedSize = reservedSize;
    return AIMAPPER_ERROR_NONE;
}

AIMapper gMapper = [] {
    AIMapper mapper{};
    mapper.version = AIMAPPER_VERSION_5;
    mapper.v5.importBuffer = importBufferImpl;
    mapper.v5.freeBuffer = freeBufferImpl;
    mapper.v5.getTransportSize = getTransportSizeImpl;
    mapper.v5.lock = lockImpl;
    mapper.v5.unlock = unlockImpl;
    mapper.v5.flushLockedBuffer = flushLockedBufferImpl;
    mapper.v5.rereadLockedBuffer = rereadLockedBufferImpl;
    mapper.v5.getMetadata = getMetadataImpl;
    mapper.v5.getStandardMetadata = getStandardMetadataImpl;
    mapper.v5.setMetadata = setMetadataImpl;
    mapper.v5.setStandardMetadata = setStandardMetadataImpl;
    mapper.v5.listSupportedMetadataTypes = listSupportedMetadataTypesImpl;
    mapper.v5.dumpBuffer = dumpBufferImpl;
    mapper.v5.dumpAllBuffers = dumpAllBuffersImpl;
    mapper.v5.getReservedRegion = getReservedRegionImpl;
    return mapper;
}();

}  // namespace

extern "C" AIMapper_Error AIMapper_loadIMapper(AIMapper** outImplementation) {
    if (!outImplementation) return AIMAPPER_ERROR_BAD_VALUE;
    *outImplementation = &gMapper;
    return AIMAPPER_ERROR_NONE;
}
