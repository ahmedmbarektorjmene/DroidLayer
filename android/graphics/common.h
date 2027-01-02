// Shared layout contract between the host-backed droidlayer graphics allocator
// and mapper.
//
// Buffers are produced by the host droidlayer dma-buf allocator
// (droidlayer-gpu-allocator) and exported as dma-buf file descriptors. The
// guest side wraps each dma-buf in a gfxstream cb_handle_t-compatible
// native_handle_t so that SurfaceFlinger, the mapper HAL, and the guest
// vulkan.droidlayer ICD can import the host color buffer.
// A second file descriptor carries the shared metadata page used by the
// AIMapperV5 metadata contract and the cross-process import refcount.
#pragma once

#include <cutils/native_handle.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <string>

namespace droidlayer::graphics {

constexpr const char* kDefaultAllocatorSocketPath = "/tmp/droidlayer-alloc.sock";
constexpr const char* kAllocatorSocketEnv = "DROIDLAYER_GFX_ALLOC_SOCKET";

// gfxstream cb_handle_t contract (sysmem/gralloc_cb gralloc_cb_bp.h).
constexpr uint32_t kCbHandleMagic = 0xABFABF05;
constexpr size_t kCbHandleBytes = 88;
constexpr size_t kCbDataBytes = 76;  // sizeof(cb_handle_t) - sizeof(native_handle_t)
constexpr int kCbNumFds = 2;         // dma-buf fd + shared metadata memfd
constexpr int kCbNumInts = 17;

// Byte offsets from native_handle_t::data as verified against the pinned
// cb_handle_t layout (x86_64).
constexpr size_t kCbOffBufferFd = 0;
constexpr size_t kCbOffHostHandleRefcountFd = 4;
constexpr size_t kCbOffUsage = 12;
constexpr size_t kCbOffMmapedOffset = 20;
constexpr size_t kCbOffBufferPtr = 28;
constexpr size_t kCbOffMagic = 36;
constexpr size_t kCbOffHostHandle = 40;
constexpr size_t kCbOffFormat = 44;
constexpr size_t kCbOffDrmFormat = 48;
constexpr size_t kCbOffMmapedSize = 52;
constexpr size_t kCbOffBufferSize = 56;
constexpr size_t kCbOffExternalMetadataOffset = 60;
constexpr size_t kCbOffStride = 64;
constexpr size_t kCbOffLockedUsage = 68;

// Host dma-buf allocator protocol shared with host_allocator.cpp.
constexpr uint32_t kAllocOpCreate = 1;
constexpr uint32_t kAllocOpExport = 2;
constexpr uint32_t kAllocOpDestroy = 3;
// Allocate a linear, CPU-accessible dma-buf of an arbitrary size. Used by
// the guest libdmabufheap replacement when /dev/dma_heap is not accessible
// to the unprivileged sandbox user; the host performs the allocation through
// the kernel udmabuf exporter.
constexpr uint32_t kAllocOpCreateLinear = 4;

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

constexpr uint32_t kMetadataPageMagic = 0x4d455441;  // "META"
constexpr uint32_t kMetadataPageVersion = 2;
constexpr size_t kMetadataSlotCount = 32;
constexpr size_t kMetadataSlotSize = 1024;
constexpr size_t kMetadataSlotsOffset = 256;
constexpr size_t kMetadataPageSize = kMetadataSlotsOffset + kMetadataSlotCount * kMetadataSlotSize;

struct SharedMetadataPage {
    uint32_t magic;
    uint32_t version;
    uint32_t slotLength[kMetadataSlotCount];
    // Internal synchronization/layout fields. They live in the reserved gap
    // before the standard metadata slots.
    uint32_t importRefCount;
    uint32_t width;
    uint32_t height;
    uint32_t stride;
    uint32_t layerCount;
    uint32_t format;
    uint32_t reserved0;
    uint32_t reserved1;
    uint64_t bufferId;
    uint64_t usage;
    uint64_t allocationSize;
    uint64_t reservedOffset;
    uint64_t reservedSize;
    uint32_t drmFourcc;
    uint32_t drmModifierBacked;
    uint64_t drmModifier;
    uint64_t drmOffset;
};
static_assert(offsetof(SharedMetadataPage, slotLength) == 8);
static_assert(offsetof(SharedMetadataPage, importRefCount) == 136);
static_assert(sizeof(SharedMetadataPage) <= kMetadataSlotsOffset);

// Display frame publication protocol between the composer HAL and the host
// Wayland presenter. One SOCK_SEQPACKET message is accompanied by the
// dma-buf file descriptor (and, when |kDisplayFrameFlagHasFence| is set, an
// acquire sync_file fd) through SCM_RIGHTS.
constexpr uint32_t kDisplayFrameMagic = 0x46444c41;  // "ALDF"
constexpr uint32_t kDisplayFrameVersion = 1;
constexpr uint32_t kDisplayFrameFlagHasFence = 1u << 0;

struct DisplayFrameMessage {
    uint32_t magic;
    uint32_t version;
    uint64_t seq;
    uint64_t bufferId;
    uint32_t width;
    uint32_t height;
    uint32_t stride;
    uint32_t format;
    uint32_t drmFourcc;
    uint32_t flags;
    uint64_t drmModifier;
    uint64_t drmOffset;
    uint64_t size;
    uint32_t reserved[2];
};
static_assert(sizeof(DisplayFrameMessage) == 80);

// Presenter-to-composer acknowledgement sent back over the same SEQPACKET
// connection once the host Wayland compositor has released the wl_buffer
// backing |seq| (or the presenter dropped the frame without presenting it).
// The composer uses this to signal the display present and layer release
// fences, so SurfaceFlinger does not overwrite a client target buffer while
// the desktop compositor is still sampling it.
constexpr uint32_t kDisplayAckMagic = 0x4b434144;  // "DACK"
constexpr uint32_t kDisplayAckVersion = 1;

struct DisplayAckMessage {
    uint64_t seq;
    uint32_t magic;
    uint32_t version;
};
static_assert(sizeof(DisplayAckMessage) == 16);

inline uint64_t alignUp(uint64_t value, uint64_t alignment) {
    return (value + alignment - 1) & ~(alignment - 1);
}

inline std::string allocatorSocketPath() {
    const char* env = std::getenv(kAllocatorSocketEnv);
    if (env && env[0] != '\0') return std::string(env);
    return std::string(kDefaultAllocatorSocketPath);
}

inline uint32_t readCbU32(const uint8_t* data, size_t offset) {
    uint32_t value = 0;
    std::memcpy(&value, data + offset, sizeof(value));
    return value;
}

inline uint64_t readCbU64(const uint8_t* data, size_t offset) {
    uint64_t value = 0;
    std::memcpy(&value, data + offset, sizeof(value));
    return value;
}

inline void writeCbU32(uint8_t* data, size_t offset, uint32_t value) {
    std::memcpy(data + offset, &value, sizeof(value));
}

inline void writeCbU64(uint8_t* data, size_t offset, uint64_t value) {
    std::memcpy(data + offset, &value, sizeof(value));
}

inline bool isCbHandleValid(const native_handle_t* handle) {
    if (!handle) return false;
    if (handle->version != static_cast<int>(sizeof(native_handle_t))) return false;
    if (handle->numFds < 1 || handle->numFds > 2) return false;
    if ((handle->numFds + handle->numInts) * static_cast<int>(sizeof(int)) !=
        static_cast<int>(kCbDataBytes)) {
        return false;
    }
    const auto* data = reinterpret_cast<const uint8_t*>(handle->data);
    return readCbU32(data, kCbOffMagic) == kCbHandleMagic;
}

inline uint32_t cbHostHandle(const native_handle_t* handle) {
    return readCbU32(reinterpret_cast<const uint8_t*>(handle->data), kCbOffHostHandle);
}

inline uint32_t cbFormat(const native_handle_t* handle) {
    return readCbU32(reinterpret_cast<const uint8_t*>(handle->data), kCbOffFormat);
}

inline uint32_t cbDrmFormat(const native_handle_t* handle) {
    return readCbU32(reinterpret_cast<const uint8_t*>(handle->data), kCbOffDrmFormat);
}

inline uint32_t cbStride(const native_handle_t* handle) {
    return readCbU32(reinterpret_cast<const uint8_t*>(handle->data), kCbOffStride);
}

inline uint32_t cbBufferSize(const native_handle_t* handle) {
    return readCbU32(reinterpret_cast<const uint8_t*>(handle->data), kCbOffBufferSize);
}

inline uint64_t cbMmapedOffset(const native_handle_t* handle) {
    return readCbU64(reinterpret_cast<const uint8_t*>(handle->data), kCbOffMmapedOffset);
}

inline int connectAllocatorSocket() {
    const std::string path = allocatorSocketPath();
    if (path.size() >= sizeof(sockaddr_un::sun_path)) {
        errno = ENAMETOOLONG;
        return -1;
    }
    int fd = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0);
    if (fd < 0) return -1;
    timeval timeout{};
    timeout.tv_sec = 5;
    timeout.tv_usec = 0;
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout));
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof(timeout));
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    std::strncpy(addr.sun_path, path.c_str(), sizeof(addr.sun_path) - 1);
    if (connect(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0) {
        int saved = errno;
        close(fd);
        errno = saved;
        return -1;
    }
    return fd;
}

// Performs one request/response exchange on the kumquat allocator socket.
// The protocol uses a fresh connection per request so the host event loop
// never blocks on idle guest clients.
inline int allocatorRequest(const void* request, size_t requestSize, AllocatorResponse* response,
                            int* outFd) {
    if (!request || !response) {
        errno = EINVAL;
        return -1;
    }
    std::memset(response, 0, sizeof(*response));
    if (outFd) *outFd = -1;
    int sock = connectAllocatorSocket();
    if (sock < 0) return -1;

    ssize_t sent = send(sock, request, requestSize, MSG_NOSIGNAL);
    if (sent != static_cast<ssize_t>(requestSize)) {
        int saved = errno ? errno : EIO;
        close(sock);
        errno = saved;
        return -1;
    }

    char control[CMSG_SPACE(sizeof(int) * 8)] = {};
    iovec iov{};
    iov.iov_base = response;
    iov.iov_len = sizeof(*response);
    msghdr msg{};
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control;
    msg.msg_controllen = sizeof(control);

    ssize_t received = -1;
    do {
        received = recvmsg(sock, &msg, MSG_CMSG_CLOEXEC);
    } while (received < 0 && errno == EINTR);
    if (received < 0) {
        int saved = errno;
        close(sock);
        errno = saved;
        return -1;
    }
    if (received != static_cast<ssize_t>(sizeof(*response)) || (msg.msg_flags & MSG_CTRUNC)) {
        close(sock);
        errno = EPROTO;
        return -1;
    }

    int receivedFd = -1;
    for (cmsghdr* cmsg = CMSG_FIRSTHDR(&msg); cmsg; cmsg = CMSG_NXTHDR(&msg, cmsg)) {
        if (cmsg->cmsg_level != SOL_SOCKET || cmsg->cmsg_type != SCM_RIGHTS) continue;
        size_t count = (cmsg->cmsg_len - CMSG_LEN(0)) / sizeof(int);
        const int* fds = reinterpret_cast<const int*>(CMSG_DATA(cmsg));
        for (size_t i = 0; i < count; i++) {
            if (receivedFd < 0 && outFd && fds[i] >= 0) {
                receivedFd = fds[i];
            } else if (fds[i] >= 0) {
                close(fds[i]);
            }
        }
    }
    close(sock);
    if (response->status != 0) {
        if (receivedFd >= 0) close(receivedFd);
        errno = -response->status > 0 ? -response->status : EIO;
        return -1;
    }
    if (outFd) {
        if (receivedFd < 0) {
            errno = EPROTO;
            return -1;
        }
        *outFd = receivedFd;
    } else if (receivedFd >= 0) {
        close(receivedFd);
    }
    return 0;
}

// Builds the cb_handle_t-compatible int array (the 17 ints that follow the two
// file descriptors in native_handle_t::data).
inline void fillCbHandleInts(int32_t* ints, uint32_t hostHandle, uint64_t usage,
                             uint64_t mmapedOffset, uint32_t format, uint32_t drmFormat,
                             uint32_t mmapedSize, uint32_t bufferSize, uint32_t stride) {
    uint8_t data[kCbDataBytes] = {};
    writeCbU64(data, kCbOffUsage, usage);
    writeCbU64(data, kCbOffMmapedOffset, mmapedOffset);
    writeCbU64(data, kCbOffBufferPtr, 0);
    writeCbU32(data, kCbOffMagic, kCbHandleMagic);
    writeCbU32(data, kCbOffHostHandle, hostHandle);
    writeCbU32(data, kCbOffFormat, format);
    writeCbU32(data, kCbOffDrmFormat, drmFormat);
    writeCbU32(data, kCbOffMmapedSize, mmapedSize);
    writeCbU32(data, kCbOffBufferSize, bufferSize);
    writeCbU32(data, kCbOffExternalMetadataOffset, 0);
    writeCbU32(data, kCbOffStride, stride);
    writeCbU32(data, kCbOffLockedUsage, 0);
    std::memcpy(ints, data + kCbNumFds * sizeof(int32_t), kCbNumInts * sizeof(int32_t));
}

}  // namespace droidlayer::graphics
