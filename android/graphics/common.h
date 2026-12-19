// Shared layout contract between the host-backed andlink graphics allocator
// and mapper. The allocator returns AIDL NativeHandle buffers; the mapper
// imports them and implements the stable-C AIMapperV5 HAL over memfd memory.
#pragma once

#include <cstdint>
#include <cstddef>

namespace andlink::graphics {

constexpr int32_t kHandleMagic = 0x414c4e4b;  // "ALNK"
constexpr int32_t kHandleVersion = 1;
constexpr size_t kHandleNumFds = 1;
constexpr size_t kHandleNumInts = 28;

constexpr uint32_t kMetadataPageMagic = 0x4d455441;  // "META"
constexpr uint32_t kMetadataPageVersion = 1;
constexpr size_t kMetadataSlotCount = 32;
constexpr size_t kMetadataSlotSize = 1024;
constexpr size_t kMetadataSlotsOffset = 256;
constexpr size_t kMetadataPageSize = kMetadataSlotsOffset + kMetadataSlotCount * kMetadataSlotSize;

struct SharedMetadataPage {
    uint32_t magic;
    uint32_t version;
    uint32_t slotLength[kMetadataSlotCount];
};

enum HandleInt : size_t {
    INT_MAGIC = 0,
    INT_VERSION = 1,
    INT_WIDTH = 2,
    INT_HEIGHT = 3,
    INT_STRIDE_ELEMENTS = 4,
    INT_FORMAT = 5,
    INT_USAGE_LO = 6,
    INT_USAGE_HI = 7,
    INT_LAYER_COUNT = 8,
    INT_BUFFER_ID_LO = 9,
    INT_BUFFER_ID_HI = 10,
    INT_ALLOCATION_SIZE_LO = 11,
    INT_ALLOCATION_SIZE_HI = 12,
    INT_RESERVED_OFFSET_LO = 13,
    INT_RESERVED_OFFSET_HI = 14,
    INT_RESERVED_SIZE_LO = 15,
    INT_RESERVED_SIZE_HI = 16,
    INT_METADATA_OFFSET_LO = 17,
    INT_METADATA_OFFSET_HI = 18,
    INT_METADATA_SIZE = 19,
    INT_STRIDE_BYTES = 20,
    INT_FOURCC = 21,
    INT_MODIFIER_LO = 22,
    INT_MODIFIER_HI = 23,
    INT_DATA_OFFSET_LO = 24,
    INT_DATA_OFFSET_HI = 25,
    INT_FLAGS = 26,
    INT_TOTAL_SIZE_LO = 27,
};

inline uint64_t alignUp(uint64_t value, uint64_t alignment) {
    return (value + alignment - 1) & ~(alignment - 1);
}

inline uint32_t getLo(const int32_t* ints, HandleInt lo) {
    return static_cast<uint32_t>(ints[static_cast<size_t>(lo)]);
}
inline uint32_t getHi(const int32_t* ints, HandleInt lo, HandleInt hi) {
    return static_cast<uint32_t>(ints[static_cast<size_t>(hi)]);
}
inline uint64_t getU64(const int32_t* ints, HandleInt lo, HandleInt hi) {
    return static_cast<uint64_t>(getLo(ints, lo)) |
           (static_cast<uint64_t>(getHi(ints, lo, hi)) << 32);
}
inline int64_t getI64(const int32_t* ints, HandleInt lo, HandleInt hi) {
    return static_cast<int64_t>(getU64(ints, lo, hi));
}
inline void setU64(int32_t* ints, HandleInt lo, HandleInt hi, uint64_t value) {
    ints[static_cast<size_t>(lo)] = static_cast<int32_t>(static_cast<uint32_t>(value));
    ints[static_cast<size_t>(hi)] = static_cast<int32_t>(static_cast<uint32_t>(value >> 32));
}
inline void setI64(int32_t* ints, HandleInt lo, HandleInt hi, int64_t value) {
    setU64(ints, lo, hi, static_cast<uint64_t>(value));
}

}  // namespace andlink::graphics
