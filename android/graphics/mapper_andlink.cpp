// Stable-C AIMapperV5 implementation ("mapper.andlink.so") backing the
// host-backed allocator's memfd buffers. Uses real shared mappings and
// propagated metadata slots stored in each buffer's trailing metadata page.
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

using namespace andlink::graphics;
using namespace android::hardware::graphics::mapper;
using ::aidl::android::hardware::graphics::common::StandardMetadataType;

constexpr const char* kStandardMetadataName =
        "android.hardware.graphics.common.StandardMetadataType";
constexpr int64_t kMaxStandardMetadataType = 24;

struct ImportedBuffer {
    int fd = -1;
    uint8_t* mapping = nullptr;
    size_t mappingSize = 0;
    bool locked = false;
    std::array<int32_t, kHandleNumInts> ints{};
};

std::mutex gMutex;
std::map<const native_handle_t*, ImportedBuffer> gBuffers;

std::string slotMetadataName() {
    return kStandardMetadataName;
}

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
    if (!handle || handle->numFds != static_cast<int>(kHandleNumFds) ||
        handle->numInts < static_cast<int>(kHandleNumInts) || handle->data[0] < 0) {
        return false;
    }
    const int32_t* ints = handle->data + handle->numFds;
    if (ints[INT_MAGIC] != kHandleMagic || ints[INT_VERSION] != kHandleVersion) return false;
    if (ints[INT_WIDTH] <= 0 || ints[INT_HEIGHT] <= 0 || ints[INT_LAYER_COUNT] <= 0) return false;
    if (ints[INT_STRIDE_BYTES] <= 0 || ints[INT_STRIDE_ELEMENTS] <= 0) return false;
    if (ints[INT_METADATA_SIZE] != static_cast<int32_t>(kMetadataPageSize)) return false;
    const uint64_t metadataOffset = getU64(ints, INT_METADATA_OFFSET_LO, INT_METADATA_OFFSET_HI);
    const uint64_t allocationSize = getU64(ints, INT_ALLOCATION_SIZE_LO, INT_ALLOCATION_SIZE_HI);
    if (metadataOffset < allocationSize) return false;
    if (metadataOffset > static_cast<uint64_t>(std::numeric_limits<off_t>::max()) -
                                 kMetadataPageSize) {
        return false;
    }
    return true;
}

bool ensureMapped(ImportedBuffer& buf) {
    if (buf.mapping) return true;
    struct stat st {};
    if (fstat(buf.fd, &st) != 0 || st.st_size < 0) return false;
    const uint64_t metadataOffset = getU64(buf.ints.data(), INT_METADATA_OFFSET_LO,
                                           INT_METADATA_OFFSET_HI);
    const uint64_t required = metadataOffset + kMetadataPageSize;
    if (static_cast<uint64_t>(st.st_size) < required) return false;
    void* map = mmap(nullptr, static_cast<size_t>(st.st_size), PROT_READ | PROT_WRITE, MAP_SHARED,
                     buf.fd, 0);
    if (map == MAP_FAILED) return false;
    auto* page = reinterpret_cast<SharedMetadataPage*>(static_cast<uint8_t*>(map) + metadataOffset);
    if (page->magic != kMetadataPageMagic || page->version != kMetadataPageVersion) {
        munmap(map, static_cast<size_t>(st.st_size));
        return false;
    }
    buf.mapping = static_cast<uint8_t*>(map);
    buf.mappingSize = static_cast<size_t>(st.st_size);
    return true;
}

ImportedBuffer* findBuffer(buffer_handle_t buffer) {
    auto it = gBuffers.find(buffer);
    if (it == gBuffers.end()) return nullptr;
    return &it->second;
}

AIMapper_Error importBufferImpl(const native_handle_t* handle,
                                buffer_handle_t* outBufferHandle) {
    if (!outBufferHandle) return AIMAPPER_ERROR_BAD_VALUE;
    *outBufferHandle = nullptr;
    if (!validateRawHandle(handle)) return AIMAPPER_ERROR_BAD_BUFFER;
    int dupFd = fcntl(handle->data[0], F_DUPFD_CLOEXEC, 0);
    if (dupFd < 0) return AIMAPPER_ERROR_NO_RESOURCES;
    struct stat st {};
    if (fstat(dupFd, &st) != 0 || st.st_size < 0) {
        close(dupFd);
        return AIMAPPER_ERROR_BAD_BUFFER;
    }
    const int32_t* rawInts = handle->data + handle->numFds;
    const uint64_t metadataOffset = getU64(rawInts, INT_METADATA_OFFSET_LO, INT_METADATA_OFFSET_HI);
    if (static_cast<uint64_t>(st.st_size) < metadataOffset + kMetadataPageSize) {
        close(dupFd);
        return AIMAPPER_ERROR_BAD_BUFFER;
    }
    native_handle_t* out = native_handle_create(static_cast<int>(kHandleNumFds),
                                                static_cast<int>(kHandleNumInts));
    if (!out) {
        close(dupFd);
        return AIMAPPER_ERROR_NO_RESOURCES;
    }
    out->data[0] = dupFd;
    int32_t* outInts = out->data + out->numFds;
    memcpy(outInts, rawInts, kHandleNumInts * sizeof(int32_t));
    {
        std::lock_guard<std::mutex> lock(gMutex);
        ImportedBuffer entry;
        entry.fd = dupFd;
        memcpy(entry.ints.data(), outInts, kHandleNumInts * sizeof(int32_t));
        gBuffers.emplace(out, entry);
    }
    *outBufferHandle = out;
    return AIMAPPER_ERROR_NONE;
}

AIMapper_Error freeBufferImpl(buffer_handle_t buffer) {
    std::lock_guard<std::mutex> lock(gMutex);
    auto it = gBuffers.find(buffer);
    if (it == gBuffers.end()) return AIMAPPER_ERROR_BAD_BUFFER;
    if (it->second.mapping) {
        munmap(it->second.mapping, it->second.mappingSize);
    }
    gBuffers.erase(it);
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
    *outNumFds = static_cast<uint32_t>(kHandleNumFds);
    *outNumInts = static_cast<uint32_t>(kHandleNumInts);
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
    if (!ensureMapped(*buf)) return AIMAPPER_ERROR_BAD_BUFFER;
    const int32_t width = buf->ints[INT_WIDTH];
    const int32_t height = buf->ints[INT_HEIGHT];
    const bool fullRegion = accessRegion.left == 0 && accessRegion.top == 0 &&
                            accessRegion.right == 0 && accessRegion.bottom == 0;
    if (!fullRegion) {
        if (accessRegion.left < 0 || accessRegion.top < 0 || accessRegion.right <= accessRegion.left ||
            accessRegion.bottom <= accessRegion.top || accessRegion.right > width ||
            accessRegion.bottom > height) {
            return AIMAPPER_ERROR_BAD_VALUE;
        }
    }
    const uint64_t dataOffset = getU64(buf->ints.data(), INT_DATA_OFFSET_LO, INT_DATA_OFFSET_HI);
    if (dataOffset > buf->mappingSize) return AIMAPPER_ERROR_BAD_BUFFER;
    *outData = buf->mapping + dataOffset;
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
    if (!buf) return -AIMAPPER_ERROR_BAD_BUFFER;
    if (!ensureMapped(*buf)) return -AIMAPPER_ERROR_BAD_BUFFER;
    const uint64_t metadataOffset = getU64(buf->ints.data(), INT_METADATA_OFFSET_LO,
                                           INT_METADATA_OFFSET_HI);
    const auto* page =
            reinterpret_cast<const SharedMetadataPage*>(buf->mapping + metadataOffset);
    const size_t slot = static_cast<size_t>(standardMetadataType);
    const uint32_t len = page->slotLength[slot];
    if (len == 0) return 0;
    if (len > kMetadataSlotSize) return -AIMAPPER_ERROR_BAD_VALUE;
    if (!destBuffer || destBufferSize < len) return static_cast<int32_t>(len);
    const uint8_t* src = buf->mapping + metadataOffset + kMetadataSlotsOffset +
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
    if (!buf) return AIMAPPER_ERROR_BAD_BUFFER;
    if (!ensureMapped(*buf)) return AIMAPPER_ERROR_BAD_BUFFER;
    const uint64_t metadataOffset = getU64(buf->ints.data(), INT_METADATA_OFFSET_LO,
                                           INT_METADATA_OFFSET_HI);
    auto* page = reinterpret_cast<SharedMetadataPage*>(buf->mapping + metadataOffset);
    const size_t slot = static_cast<size_t>(standardMetadataType);
    uint8_t* dest = buf->mapping + metadataOffset + kMetadataSlotsOffset + slot * kMetadataSlotSize;
    if (metadataSize > 0) memcpy(dest, metadata, metadataSize);
    page->slotLength[slot] = static_cast<uint32_t>(metadataSize);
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
    if (!buf) return AIMAPPER_ERROR_BAD_BUFFER;
    if (!ensureMapped(*buf)) return AIMAPPER_ERROR_BAD_BUFFER;
    const uint64_t metadataOffset = getU64(buf->ints.data(), INT_METADATA_OFFSET_LO,
                                           INT_METADATA_OFFSET_HI);
    const auto* page =
            reinterpret_cast<const SharedMetadataPage*>(buf->mapping + metadataOffset);
    for (size_t type = 1; type <= static_cast<size_t>(kMaxStandardMetadataType); type++) {
        const uint32_t len = page->slotLength[type];
        if (len == 0 || len > kMetadataSlotSize) continue;
        const uint8_t* data =
                buf->mapping + metadataOffset + kMetadataSlotsOffset + type * kMetadataSlotSize;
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
    if (!buf) return AIMAPPER_ERROR_BAD_BUFFER;
    if (!ensureMapped(*buf)) return AIMAPPER_ERROR_BAD_BUFFER;
    const uint64_t reservedOffset = getU64(buf->ints.data(), INT_RESERVED_OFFSET_LO,
                                           INT_RESERVED_OFFSET_HI);
    const uint64_t reservedSize = getU64(buf->ints.data(), INT_RESERVED_SIZE_LO,
                                         INT_RESERVED_SIZE_HI);
    if (reservedOffset > buf->mappingSize || reservedSize > buf->mappingSize - reservedOffset) {
        return AIMAPPER_ERROR_BAD_BUFFER;
    }
    *outReservedRegion = buf->mapping + reservedOffset;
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
