// DroidLayer guest libdmabufheap replacement.
//
// Keeps the exact android-17.0.0_r2 BufferAllocator ABI/layout, but when the
// guest cannot open /dev/dma_heap/<name> (the sandbox exposes a fresh /dev
// tmpfs and host dma-heap nodes are root-only), delegates linear dma-buf
// allocation to the existing host droidlayer-gpu-allocator over its
// SOCK_SEQPACKET control socket. The host allocates a real kernel dma-buf
// through /dev/udmabuf and returns the fd via SCM_RIGHTS.
#include <BufferAllocator/BufferAllocator.h>

#include "common.h"

#include <errno.h>
#include <fcntl.h>
#include <linux/dma-buf.h>
#include <linux/dma-heap.h>
#include <stdlib.h>
#include <sys/types.h>
#include <unistd.h>

#include <memory>
#include <mutex>
#include <shared_mutex>
#include <string>
#include <unordered_set>

#include <android-base/unique_fd.h>

namespace {

int HostLinearAlloc(size_t len, const std::string& buf_name) {
    droidlayer::graphics::AllocatorRequestLinear request{};
    request.size = static_cast<uint64_t>(len);
    droidlayer::graphics::AllocatorResponse response{};
    int fd = -1;
    if (droidlayer::graphics::allocatorRequest(&request, sizeof(request), &response, &fd) != 0) {
        return -1;
    }
    if (fd < 0) {
        errno = EPROTO;
        return -1;
    }
    if (!buf_name.empty()) {
        (void)BufferAllocator::DmabufSetName(static_cast<unsigned int>(fd), buf_name);
    }
    return fd;
}

constexpr char kDmaHeapRoot[] = "/dev/dma_heap/";

}  // namespace

int BufferAllocator::OpenDmabufHeap(const std::string& heap_name) {
    std::shared_lock<std::shared_mutex> slock(dmabuf_heap_fd_mutex_);
    auto it = dmabuf_heap_fds_.find(heap_name);
    if (it != dmabuf_heap_fds_.end()) return it->second;

    slock.unlock();
    std::unique_lock<std::shared_mutex> ulock(dmabuf_heap_fd_mutex_);
    it = dmabuf_heap_fds_.find(heap_name);
    if (it != dmabuf_heap_fds_.end()) return it->second;

    std::string heap_path = kDmaHeapRoot + heap_name;
    int fd = TEMP_FAILURE_RETRY(open(heap_path.c_str(), O_RDONLY | O_CLOEXEC));
    if (fd < 0) return -errno;

    dmabuf_heap_fds_.insert({heap_name, android::base::unique_fd(fd)});
    return fd;
}

BufferAllocator::BufferAllocator() = default;
BufferAllocator::~BufferAllocator() = default;

int BufferAllocator::MapNameToIonHeap(const std::string&, const std::string&, unsigned int,
                                      unsigned int, unsigned int) {
    return 0;
}

static int DmabufAllocInternal(const std::string& heap_name, size_t len, int heap_fd,
                               const std::string& buf_name) {
    if (heap_fd < 0) return heap_fd;

    struct dma_heap_allocation_data heap_data{
        .len = len,
        .fd_flags = O_RDWR | O_CLOEXEC,
    };
    auto ret = TEMP_FAILURE_RETRY(ioctl(heap_fd, DMA_HEAP_IOCTL_ALLOC, &heap_data));
    if (ret < 0) return -1;

    if (heap_data.fd >= 0) {
        const std::string& name = buf_name.empty() ? heap_name : buf_name;
        (void)BufferAllocator::DmabufSetName(heap_data.fd, name);
    }
    return static_cast<int>(heap_data.fd);
}

int BufferAllocator::DmabufAlloc(const std::string& heap_name, size_t len, int heap_fd) {
    return DmabufAllocInternal(heap_name, len, heap_fd, "");
}

int BufferAllocator::DmabufSetName(unsigned int dmabuf_fd, const std::string& name) {
    const std::string truncated_name = name.substr(0, DMA_BUF_NAME_LEN - 1);
    return TEMP_FAILURE_RETRY(ioctl(dmabuf_fd, DMA_BUF_SET_NAME_B, truncated_name.c_str()));
}

int BufferAllocator::Alloc(const std::string& heap_name, size_t len, const std::string& buf_name,
                           unsigned int) {
    int dma_buf_heap_fd = OpenDmabufHeap(heap_name);
    if (dma_buf_heap_fd >= 0) {
        int native_fd = DmabufAllocInternal(heap_name, len, dma_buf_heap_fd, buf_name);
        if (native_fd >= 0) return native_fd;
        if (errno != EACCES && errno != EPERM && errno != ENOENT && errno != ENOSYS) return -1;
    }
    return HostLinearAlloc(len, buf_name);
}

int BufferAllocator::Alloc(const std::string& heap_name, size_t len, unsigned int) {
    return Alloc(heap_name, len, std::string(), 0);
}

int BufferAllocator::Alloc(const std::string& heap_name, size_t len, unsigned int heap_flags,
                           size_t) {
    return Alloc(heap_name, len, heap_flags);
}

int BufferAllocator::AllocSystem(bool cpu_access_needed, size_t len, const std::string& buf_name,
                                 unsigned int heap_flags) {
    if (!cpu_access_needed) {
        static bool uncached_dmabuf_system_heap_support = []() -> bool {
            auto dmabuf_heap_list = BufferAllocator::GetDmabufHeapList();
            return (dmabuf_heap_list.find(kDmabufSystemUncachedHeapName) != dmabuf_heap_list.end());
        }();
        if (uncached_dmabuf_system_heap_support) {
            int dma_buf_heap_fd = OpenDmabufHeap(kDmabufSystemUncachedHeapName);
            if (dma_buf_heap_fd >= 0) {
                int native_fd = DmabufAllocInternal(kDmabufSystemUncachedHeapName, len,
                                                    dma_buf_heap_fd, buf_name);
                if (native_fd >= 0) return native_fd;
            }
        }
    }
    return Alloc(kDmabufSystemHeapName, len, buf_name, heap_flags);
}

int BufferAllocator::AllocSystem(bool cpu_access_needed, size_t len, unsigned int heap_flags) {
    return AllocSystem(cpu_access_needed, len, std::string(), heap_flags);
}

int BufferAllocator::AllocSystem(bool cpu_access_needed, size_t len, unsigned int heap_flags,
                                 size_t) {
    return AllocSystem(cpu_access_needed, len, heap_flags);
}

int BufferAllocator::DoSync(unsigned int dmabuf_fd, bool start, SyncType sync_type) {
    struct dma_buf_sync sync = {
        .flags = (start ? DMA_BUF_SYNC_START : DMA_BUF_SYNC_END) |
                static_cast<uint64_t>(sync_type),
    };
    return TEMP_FAILURE_RETRY(ioctl(dmabuf_fd, DMA_BUF_IOCTL_SYNC, &sync));
}

int BufferAllocator::CpuSyncStart(unsigned int dmabuf_fd, SyncType sync_type) {
    return DoSync(dmabuf_fd, true, sync_type);
}

int BufferAllocator::CpuSyncStart(unsigned int dmabuf_fd, SyncType sync_type,
                                  const CustomCpuSyncLegacyIon&, void*) {
    return CpuSyncStart(dmabuf_fd, sync_type);
}

int BufferAllocator::CpuSyncEnd(unsigned int dmabuf_fd, SyncType sync_type) {
    return DoSync(dmabuf_fd, false, sync_type);
}

int BufferAllocator::CpuSyncEnd(unsigned int dmabuf_fd, SyncType sync_type,
                                const CustomCpuSyncLegacyIon&, void*) {
    return CpuSyncEnd(dmabuf_fd, sync_type);
}

std::unordered_set<std::string> BufferAllocator::GetDmabufHeapList() {
    std::unordered_set<std::string> heap_list;
    std::unique_ptr<DIR, int (*)(DIR*)> dir(opendir(kDmaHeapRoot), closedir);
    if (dir) {
        struct dirent* dent;
        while ((dent = readdir(dir.get()))) {
            if (!strcmp(dent->d_name, ".") || !strcmp(dent->d_name, "..")) continue;
            heap_list.insert(dent->d_name);
        }
    }
    return heap_list;
}

bool BufferAllocator::CheckIonSupport() {
    return false;
}
