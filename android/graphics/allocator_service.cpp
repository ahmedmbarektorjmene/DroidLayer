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
using namespace andlink::graphics;
using namespace android::hardware::graphics::mapper;

constexpr const char* kStandardMetadataName =
        "android.hardware.graphics.common.StandardMetadataType";
constexpr const char* kComponentTypeName =
        "android.hardware.graphics.common.PlaneLayoutComponentType";
constexpr const char* kCompressionName = "android.hardware.graphics.common.Compression";
constexpr const char* kInterlacedName = "android.hardware.graphics.common.Interlaced";
constexpr const char* kChromaSitingName = "android.hardware.graphics.common.ChromaSiting";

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
        default:
            return 0;
    }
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
        const uint64_t strideBytes = alignUp(width * static_cast<uint64_t>(bpp), 64);
        if (strideBytes == 0 || strideBytes > UINT32_MAX) return badDescriptor();
        const uint64_t layerCount = static_cast<uint64_t>(in_descriptor.layerCount);
        if (height > UINT64_MAX / strideBytes) return badDescriptor();
        const uint64_t planeSize = strideBytes * height;
        if (layerCount > UINT64_MAX / planeSize) return badDescriptor();
        const uint64_t allocationSize = planeSize * layerCount;
        if (in_descriptor.reservedSize < 0 ||
            static_cast<uint64_t>(in_descriptor.reservedSize) > UINT64_MAX - allocationSize) {
            return badDescriptor();
        }
        const uint64_t reservedOffset = allocationSize;
        const uint64_t reservedSize = static_cast<uint64_t>(in_descriptor.reservedSize);
        const uint64_t metadataOffset = alignUp(allocationSize + reservedSize, 4096);
        if (metadataOffset > UINT64_MAX - kMetadataPageSize) return badDescriptor();
        const uint64_t totalSize = metadataOffset + kMetadataPageSize;
        if (totalSize > static_cast<uint64_t>(std::numeric_limits<off_t>::max())) {
            return badDescriptor();
        }
        const int32_t strideElements =
                (in_descriptor.format == PixelFormat::BLOB)
                        ? static_cast<int32_t>(strideBytes)
                        : static_cast<int32_t>(strideBytes / static_cast<uint64_t>(bpp));

        _aidl_return->stride = strideElements;
        _aidl_return->buffers.reserve(static_cast<size_t>(in_count));

        for (int32_t i = 0; i < in_count; i++) {
            int fd = memfd_create("andlink-gfx", MFD_CLOEXEC);
            if (fd < 0) return serviceError(AllocationError::NO_RESOURCES);
            if (ftruncate(fd, static_cast<off_t>(totalSize)) != 0) {
                close(fd);
                return serviceError(AllocationError::NO_RESOURCES);
            }
            void* mapped = mmap(nullptr, static_cast<size_t>(totalSize), PROT_READ | PROT_WRITE,
                                MAP_SHARED, fd, 0);
            if (mapped == MAP_FAILED) {
                close(fd);
                return serviceError(AllocationError::NO_RESOURCES);
            }
            uint8_t* bytes = static_cast<uint8_t*>(mapped);
            uint64_t bufferId = randomBufferId();
            const std::string name = descriptorName(in_descriptor);

            int32_t ints[kHandleNumInts] = {};
            ints[INT_MAGIC] = kHandleMagic;
            ints[INT_VERSION] = kHandleVersion;
            ints[INT_WIDTH] = in_descriptor.width;
            ints[INT_HEIGHT] = in_descriptor.height;
            ints[INT_STRIDE_ELEMENTS] = strideElements;
            ints[INT_FORMAT] = static_cast<int32_t>(in_descriptor.format);
            setU64(ints, INT_USAGE_LO, INT_USAGE_HI,
                   static_cast<uint64_t>(in_descriptor.usage));
            ints[INT_LAYER_COUNT] = in_descriptor.layerCount;
            setU64(ints, INT_BUFFER_ID_LO, INT_BUFFER_ID_HI, bufferId);
            setU64(ints, INT_ALLOCATION_SIZE_LO, INT_ALLOCATION_SIZE_HI, allocationSize);
            setU64(ints, INT_RESERVED_OFFSET_LO, INT_RESERVED_OFFSET_HI, reservedOffset);
            setU64(ints, INT_RESERVED_SIZE_LO, INT_RESERVED_SIZE_HI, reservedSize);
            setU64(ints, INT_METADATA_OFFSET_LO, INT_METADATA_OFFSET_HI, metadataOffset);
            ints[INT_METADATA_SIZE] = static_cast<int32_t>(kMetadataPageSize);
            ints[INT_STRIDE_BYTES] = static_cast<int32_t>(strideBytes);
            ints[INT_FOURCC] = static_cast<int32_t>(makeFourcc(in_descriptor.format));
            setU64(ints, INT_MODIFIER_LO, INT_MODIFIER_HI, 0);
            setU64(ints, INT_DATA_OFFSET_LO, INT_DATA_OFFSET_HI, 0);
            ints[INT_FLAGS] = 0;
            ints[INT_TOTAL_SIZE_LO] = static_cast<int32_t>(totalSize & 0xffffffffu);

            SharedMetadataPage* page =
                    reinterpret_cast<SharedMetadataPage*>(bytes + metadataOffset);
            memset(page, 0, sizeof(SharedMetadataPage));
            page->magic = kMetadataPageMagic;
            page->version = kMetadataPageVersion;
            writeSlot<StandardMetadataType::BUFFER_ID>(page, bytes + metadataOffset, bufferId);
            writeSlot<StandardMetadataType::NAME>(page, bytes + metadataOffset, name);
            writeSlot<StandardMetadataType::WIDTH>(page, bytes + metadataOffset,
                                                   static_cast<uint64_t>(in_descriptor.width));
            writeSlot<StandardMetadataType::HEIGHT>(page, bytes + metadataOffset,
                                                    static_cast<uint64_t>(in_descriptor.height));
            writeSlot<StandardMetadataType::LAYER_COUNT>(page, bytes + metadataOffset,
                                                         layerCount);
            writeSlot<StandardMetadataType::PIXEL_FORMAT_REQUESTED>(page, bytes + metadataOffset,
                                                                    in_descriptor.format);
            writeSlot<StandardMetadataType::PIXEL_FORMAT_FOURCC>(
                    page, bytes + metadataOffset, makeFourcc(in_descriptor.format));
            writeSlot<StandardMetadataType::PIXEL_FORMAT_MODIFIER>(page, bytes + metadataOffset,
                                                                   static_cast<uint64_t>(0));
            writeSlot<StandardMetadataType::USAGE>(page, bytes + metadataOffset,
                                                   in_descriptor.usage);
            writeSlot<StandardMetadataType::ALLOCATION_SIZE>(page, bytes + metadataOffset,
                                                             allocationSize);
            writeSlot<StandardMetadataType::PROTECTED_CONTENT>(page, bytes + metadataOffset,
                                                               static_cast<uint64_t>(0));
            ExtendableType compression;
            compression.name = kCompressionName;
            compression.value = 0;  // Compression::NONE
            writeSlot<StandardMetadataType::COMPRESSION>(page, bytes + metadataOffset, compression);
            ExtendableType interlaced;
            interlaced.name = kInterlacedName;
            interlaced.value = 0;  // Interlaced::NONE
            writeSlot<StandardMetadataType::INTERLACED>(page, bytes + metadataOffset, interlaced);
            ExtendableType chromaSiting;
            chromaSiting.name = kChromaSitingName;
            chromaSiting.value = 0;  // ChromaSiting::NONE
            writeSlot<StandardMetadataType::CHROMA_SITING>(page, bytes + metadataOffset,
                                                           chromaSiting);
            writeSlot<StandardMetadataType::PLANE_LAYOUTS>(
                    page, bytes + metadataOffset, makePlaneLayouts(in_descriptor, bpp, strideBytes,
                                                                    planeSize));
            using ::aidl::android::hardware::graphics::common::Rect;
            std::vector<Rect> crop = {Rect{0, 0, in_descriptor.width, in_descriptor.height}};
            writeSlot<StandardMetadataType::CROP>(page, bytes + metadataOffset, crop);
            writeSlot<StandardMetadataType::DATASPACE>(page, bytes + metadataOffset,
                                                       Dataspace::UNKNOWN);
            writeSlot<StandardMetadataType::BLEND_MODE>(page, bytes + metadataOffset,
                                                        BlendMode::INVALID);
            writeSlot<StandardMetadataType::SMPTE2086>(
                    page, bytes + metadataOffset,
                    std::optional<::aidl::android::hardware::graphics::common::Smpte2086>{});
            writeSlot<StandardMetadataType::CTA861_3>(
                    page, bytes + metadataOffset,
                    std::optional<::aidl::android::hardware::graphics::common::Cta861_3>{});
            writeSlot<StandardMetadataType::SMPTE2094_40>(
                    page, bytes + metadataOffset,
                    std::optional<std::vector<uint8_t>>{});
            writeSlot<StandardMetadataType::SMPTE2094_10>(
                    page, bytes + metadataOffset,
                    std::optional<std::vector<uint8_t>>{});
            writeSlot<StandardMetadataType::STRIDE>(page, bytes + metadataOffset,
                                                    static_cast<uint32_t>(strideElements));
            writeSlot<StandardMetadataType::SMPTE2094_50>(
                    page, bytes + metadataOffset,
                    std::optional<std::vector<uint8_t>>{});
            munmap(mapped, static_cast<size_t>(totalSize));

            NativeHandle handle;
            handle.fds.emplace_back(fd);
            handle.ints.assign(ints, ints + kHandleNumInts);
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
        *_aidl_return = "andlink";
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
    fprintf(stderr, "allocator: registered %s (memfd-backed) mapper suffix=andlink\n",
            name.c_str());
    ABinderProcess_joinThreadPool();
    return 0;
}
