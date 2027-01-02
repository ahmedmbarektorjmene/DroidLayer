/* DroidLayer native audio HAL module for Android x86_64.
 *
 * This is a standard legacy audio HW module (audio_hw_device_t) loaded by the
 * genuine Android HIDL audio service. It implements the primary and remote
 * submix modules in terms of a host PipeWire bridge: each opened output or
 * input stream receives a memfd shared ring from the bridge and exchanges PCM
 * directly through that ring. Per-application remote submix addresses created
 * by Android AudioPolicy dynamic policy mixes carry the owning UID/package so
 * the host bridge publishes one individually controllable PipeWire stream. */

#ifndef MODULE_SUBMIX
#define MODULE_SUBMIX 0
#endif

#include <atomic>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <fcntl.h>
#include <linux/futex.h>
#include <mutex>
#include <string>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <sys/un.h>
#include <unistd.h>

#include <hardware/audio.h>
#include <hardware/hardware.h>
#include <log/log.h>

#include "audio_ring.h"

namespace {

struct dl_stream;

struct dl_device {
    audio_hw_device_t hw;
    std::mutex lock;
    audio_mode_t mode;
    bool mic_mute;
    bool master_mute;
};

static void wake_futex(uint32_t *addr) {
    syscall(SYS_futex, addr, FUTEX_WAKE, 0x7fffffff, nullptr, nullptr, 0);
}

static void mark_active(dl_ring_header *hdr) {
    if (!hdr) return;
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    uint64_t now = static_cast<uint64_t>(ts.tv_sec) * 1000000000ull +
                   static_cast<uint64_t>(ts.tv_nsec);
    __atomic_store_n(&hdr->last_active_ns, now, __ATOMIC_RELEASE);
}

static bool buffer_has_audio(const void *buffer, size_t bytes) {
    const uint8_t *p = static_cast<const uint8_t *>(buffer);
    for (size_t i = 0; i < bytes; ++i) {
        if (p[i] != 0) return true;
    }
    return false;
}

static void wait_futex(uint32_t *addr, uint32_t expected, int timeout_ms) {
    struct timespec ts;
    ts.tv_sec = timeout_ms / 1000;
    ts.tv_nsec = (timeout_ms % 1000) * 1000000L;
    syscall(SYS_futex, addr, FUTEX_WAIT, expected, &ts, nullptr, 0);
}

static int send_all(int fd, const void *data, size_t len) {
    const uint8_t *p = static_cast<const uint8_t *>(data);
    while (len > 0) {
        ssize_t n = send(fd, p, len, MSG_NOSIGNAL);
        if (n < 0) {
            if (errno == EINTR) continue;
            return -errno;
        }
        if (n == 0) return -EPIPE;
        p += n;
        len -= static_cast<size_t>(n);
    }
    return 0;
}

static int recv_all_with_fd(int fd, void *data, size_t len, int *out_fd) {
    uint8_t *p = static_cast<uint8_t *>(data);
    size_t remaining = len;
    bool fd_received = false;
    if (out_fd) *out_fd = -1;
    while (remaining > 0) {
        struct iovec iov = {p, remaining};
        char cbuf[CMSG_SPACE(sizeof(int))];
        struct msghdr msg = {};
        msg.msg_iov = &iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf;
        msg.msg_controllen = sizeof(cbuf);
        ssize_t n = recvmsg(fd, &msg, MSG_CMSG_CLOEXEC);
        if (n < 0) {
            if (errno == EINTR) continue;
            return -errno;
        }
        if (n == 0) return -EPIPE;
        if (msg.msg_flags & MSG_CTRUNC) return -EPROTO;
        if (!fd_received && out_fd) {
            for (struct cmsghdr *c = CMSG_FIRSTHDR(&msg); c != nullptr;
                 c = CMSG_NXTHDR(&msg, c)) {
                if (c->cmsg_level == SOL_SOCKET && c->cmsg_type == SCM_RIGHTS &&
                    c->cmsg_len >= CMSG_LEN(sizeof(int))) {
                    memcpy(out_fd, CMSG_DATA(c), sizeof(int));
                    fd_received = true;
                    break;
                }
            }
        }
        p += n;
        remaining -= static_cast<size_t>(n);
    }
    return 0;
}

struct dl_stream {
    union {
        audio_stream_out_t out;
        audio_stream_in_t in;
        audio_stream_t common;
    };
    dl_device *dev;
    int kind;
    int fd;
    int shared_fd;
    void *mapping;
    size_t map_size;
    dl_ring_header *hdr;
    uint8_t *ring;
    std::string address;
    std::mutex lock;
    uint64_t frames_written;
    uint64_t frames_read;
    uint64_t input_frames_lost;
    std::atomic<bool> in_standby{false};
};

static void notify_host(dl_stream *s) {
    if (!s || s->fd < 0) return;
    const uint8_t wake = 1;
    ssize_t ignored = send(s->fd, &wake, 1, MSG_DONTWAIT | MSG_NOSIGNAL);
    (void)ignored;
}

static dl_stream *stream_from_out(const audio_stream_out_t *s) {
    return reinterpret_cast<dl_stream *>(
            const_cast<audio_stream_out_t *>(s));
}

static dl_stream *stream_from_in(const audio_stream_in_t *s) {
    return reinterpret_cast<dl_stream *>(
            const_cast<audio_stream_in_t *>(s));
}

static dl_stream *stream_from_common(const audio_stream_t *s) {
    return reinterpret_cast<dl_stream *>(const_cast<audio_stream_t *>(s));
}

static int open_host_stream(int kind, const char *address, uint32_t devices,
                            uint32_t flags, dl_stream **out_stream,
                            int *out_shared_fd, dl_ring_header **out_hdr,
                            void **out_map, size_t *out_map_size) {
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0) return -errno;
    struct sockaddr_un addr = {};
    addr.sun_family = AF_UNIX;
    if (strlen(DL_AUDIO_SOCKET) >= sizeof(addr.sun_path)) {
        close(fd);
        return -ENAMETOOLONG;
    }
    strncpy(addr.sun_path, DL_AUDIO_SOCKET, sizeof(addr.sun_path) - 1);
    int rc = 0;
    for (int attempt = 0; attempt < 100; ++attempt) {
        if (connect(fd, reinterpret_cast<struct sockaddr *>(&addr),
                    sizeof(addr)) == 0) {
            break;
        }
        rc = -errno;
        if (rc != -ENOENT && rc != -ECONNREFUSED) break;
        usleep(20000);
    }
    if (rc != 0) {
        close(fd);
        return rc;
    }
    dl_open_request req = {};
    req.magic = DL_AUDIO_MAGIC;
    req.version = DL_AUDIO_PROTO_VERSION;
    req.kind = static_cast<uint32_t>(kind);
    req.devices = devices;
    req.flags = flags;
    req.sample_rate = DL_AUDIO_SAMPLE_RATE;
    req.channel_mask = kind == DL_KIND_OUTPUT ? AUDIO_CHANNEL_OUT_STEREO
                                              : AUDIO_CHANNEL_IN_STEREO;
    req.format = AUDIO_FORMAT_PCM_16_BIT;
    if (address) {
        strncpy(req.address, address, sizeof(req.address) - 1);
    }
    rc = send_all(fd, &req, sizeof(req));
    if (rc != 0) {
        close(fd);
        return rc;
    }
    dl_open_response resp = {};
    int shared_fd = -1;
    rc = recv_all_with_fd(fd, &resp, sizeof(resp), &shared_fd);
    if (rc != 0) {
        ALOGE("droidlayer audio: recv open response failed rc=%d", rc);
        if (shared_fd >= 0) close(shared_fd);
        close(fd);
        return rc;
    }
    if (resp.magic != DL_AUDIO_MAGIC || resp.status != 0 || shared_fd < 0 ||
        resp.capacity == 0 || resp.data_offset < sizeof(dl_ring_header)) {
        ALOGE("droidlayer audio: bad open response magic=0x%x status=%d fd=%d cap=%u off=%u",
              resp.magic, resp.status, shared_fd, resp.capacity,
              resp.data_offset);
        if (shared_fd >= 0) close(shared_fd);
        close(fd);
        return -EIO;
    }
    size_t map_size = static_cast<size_t>(resp.data_offset) + resp.capacity;
    void *mapping = mmap(nullptr, map_size, PROT_READ | PROT_WRITE,
                         MAP_SHARED, shared_fd, 0);
    if (mapping == MAP_FAILED) {
        int e = -errno;
        ALOGE("droidlayer audio: mmap failed: %s", strerror(-e));
        close(shared_fd);
        close(fd);
        return e;
    }
    dl_ring_header *hdr = static_cast<dl_ring_header *>(mapping);
    if (hdr->magic != DL_AUDIO_MAGIC || hdr->capacity != resp.capacity) {
        ALOGE("droidlayer audio: bad ring header magic=0x%x cap=%u respcap=%u",
              hdr->magic, hdr->capacity, resp.capacity);
        munmap(mapping, map_size);
        close(shared_fd);
        close(fd);
        return -EIO;
    }
    if (out_stream) *out_stream = nullptr;
    *out_shared_fd = shared_fd;
    *out_hdr = hdr;
    *out_map = mapping;
    *out_map_size = map_size;
    return fd;
}

static void close_stream_transport(dl_stream *s) {
    if (s->hdr) {
        __atomic_store_n(&s->hdr->closed, 1, __ATOMIC_RELEASE);
        wake_futex(&s->hdr->write_pos);
        wake_futex(&s->hdr->read_pos);
    }
    if (s->mapping && s->mapping != MAP_FAILED) {
        munmap(s->mapping, s->map_size);
    }
    if (s->shared_fd >= 0) close(s->shared_fd);
    if (s->fd >= 0) close(s->fd);
    s->mapping = nullptr;
    s->hdr = nullptr;
    s->shared_fd = -1;
    s->fd = -1;
}

/* ---- audio_stream common methods ---- */
static uint32_t common_get_sample_rate(const audio_stream_t *) {
    return DL_AUDIO_SAMPLE_RATE;
}
static int common_set_sample_rate(audio_stream_t *, uint32_t) { return 0; }
static size_t common_get_buffer_size(const audio_stream_t *) {
    /* 1024 S16 stereo frames (~21 ms). */
    return 4096;
}
static audio_channel_mask_t common_get_channels(const audio_stream_t *stream) {
    dl_stream *s = stream_from_common(stream);
    return s->kind == DL_KIND_OUTPUT ? AUDIO_CHANNEL_OUT_STEREO
                                     : AUDIO_CHANNEL_IN_STEREO;
}
static audio_format_t common_get_format(const audio_stream_t *) {
    return AUDIO_FORMAT_PCM_16_BIT;
}
static int common_set_format(audio_stream_t *, audio_format_t format) {
    return format == AUDIO_FORMAT_PCM_16_BIT ? 0 : -EINVAL;
}
static int common_standby(audio_stream_t *stream) {
    dl_stream *s = stream_from_common(stream);
    s->in_standby.store(true, std::memory_order_release);
    if (s->hdr) {
        wake_futex(&s->hdr->write_pos);
        wake_futex(&s->hdr->read_pos);
    }
    return 0;
}
static int common_dump(const audio_stream_t *, int fd) {
    const char *text = "droidlayer audio stream\n";
    ssize_t ignored = write(fd, text, strlen(text));
    (void)ignored;
    return 0;
}
static audio_devices_t common_get_device(const audio_stream_t *stream) {
    dl_stream *s = stream_from_common(stream);
#if MODULE_SUBMIX
    return s->kind == DL_KIND_OUTPUT ? AUDIO_DEVICE_OUT_REMOTE_SUBMIX
                                     : AUDIO_DEVICE_IN_REMOTE_SUBMIX;
#else
    return s->kind == DL_KIND_OUTPUT ? AUDIO_DEVICE_OUT_SPEAKER
                                     : AUDIO_DEVICE_IN_BUILTIN_MIC;
#endif
}
static int common_set_device(audio_stream_t *, audio_devices_t) { return 0; }
static int common_set_parameters(audio_stream_t *, const char *) { return 0; }
static char *common_get_parameters(const audio_stream_t *, const char *) {
    return strdup("");
}
static int common_add_audio_effect(const audio_stream_t *, effect_handle_t) {
    return 0;
}
static int common_remove_audio_effect(const audio_stream_t *, effect_handle_t) {
    return 0;
}

/* ---- audio_stream_out methods ---- */
static uint32_t out_get_latency(const audio_stream_out_t *) { return 20; }
static int out_set_volume(audio_stream_out_t *, float, float) { return 0; }

static ssize_t out_write(audio_stream_out_t *stream, const void *buffer,
                         size_t bytes) {
    dl_stream *s = stream_from_out(stream);
    if (!s->hdr || bytes == 0) return bytes == 0 ? 0 : -ENODEV;
    s->in_standby.store(false, std::memory_order_release);
    if (!buffer_has_audio(buffer, bytes)) {
        /* Silence is represented as an empty ring by the bridge, which
         * zero-fills PipeWire buffers on demand. Dropping silence here keeps
         * an idle playback thread from stalling on a full ring when no host
         * PipeWire node is published. */
        return static_cast<ssize_t>(bytes);
    }
    mark_active(s->hdr);
    notify_host(s);
    const uint8_t *src = static_cast<const uint8_t *>(buffer);
    size_t remaining = bytes;
    const uint32_t frame = s->hdr->frame_bytes;
    const uint32_t capacity = s->hdr->capacity;
    uint8_t *data = reinterpret_cast<uint8_t *>(s->hdr) +
                    DL_AUDIO_HEADER_SIZE;
    int stalled_waits = 0;
    while (remaining > 0) {
        uint32_t wp = __atomic_load_n(&s->hdr->write_pos, __ATOMIC_ACQUIRE);
        uint32_t rp = __atomic_load_n(&s->hdr->read_pos, __ATOMIC_ACQUIRE);
        if (__atomic_load_n(&s->hdr->closed, __ATOMIC_ACQUIRE)) return -ENODEV;
        if (s->in_standby.load(std::memory_order_acquire)) return -ENODEV;
        uint32_t used = wp - rp;
        if (used >= capacity) {
            /* Never block AudioFlinger indefinitely: a stalled consumer must
             * not deadlock closeOutput()/requestExitAndWait(). After 100 ms
             * drop the stale ring contents so fresh audio can proceed. */
            if (++stalled_waits >= 5) {
                __atomic_store_n(&s->hdr->read_pos, wp, __ATOMIC_RELEASE);
                wake_futex(&s->hdr->read_pos);
                stalled_waits = 0;
                continue;
            }
            wait_futex(&s->hdr->read_pos, rp, 20);
            continue;
        }
        stalled_waits = 0;
        uint32_t space = capacity - used;
        uint32_t chunk = remaining < space ? static_cast<uint32_t>(remaining)
                                           : space;
        chunk -= chunk % frame;
        if (chunk == 0) {
            wait_futex(&s->hdr->read_pos, rp, 20);
            continue;
        }
        uint32_t offset = wp & (capacity - 1);
        uint32_t first = capacity - offset;
        if (first > chunk) first = chunk;
        memcpy(data + offset, src, first);
        if (chunk > first) memcpy(data, src + first, chunk - first);
        src += chunk;
        remaining -= chunk;
        s->frames_written += chunk / frame;
        __atomic_store_n(&s->hdr->write_pos, wp + chunk, __ATOMIC_RELEASE);
    }
    return static_cast<ssize_t>(bytes);
}

static int out_get_render_position(const audio_stream_out_t *stream,
                                   uint32_t *dsp_frames) {
    dl_stream *s = stream_from_out(stream);
    if (!dsp_frames || !s->hdr) return -EINVAL;
    uint32_t rp = __atomic_load_n(&s->hdr->read_pos, __ATOMIC_ACQUIRE);
    *dsp_frames = rp / s->hdr->frame_bytes;
    return 0;
}
static int out_get_next_write_timestamp(const audio_stream_out_t *,
                                        int64_t *timestamp) {
    if (!timestamp) return -EINVAL;
    *timestamp = 0;
    return 0;
}
static int out_set_callback(audio_stream_out_t *, stream_callback_t, void *) {
    return 0;
}
static int out_pause(audio_stream_out_t *) { return 0; }
static int out_resume(audio_stream_out_t *) { return 0; }
static int out_drain(audio_stream_out_t *, audio_drain_type_t) { return 0; }
static int out_flush(audio_stream_out_t *) { return 0; }
static int out_get_presentation_position(const audio_stream_out_t *stream,
                                         uint64_t *frames,
                                         struct timespec *timestamp) {
    dl_stream *s = stream_from_out(stream);
    if (!frames || !timestamp || !s->hdr) return -EINVAL;
    uint32_t rp = __atomic_load_n(&s->hdr->read_pos, __ATOMIC_ACQUIRE);
    *frames = rp / s->hdr->frame_bytes;
    clock_gettime(CLOCK_MONOTONIC, timestamp);
    return 0;
}
static int out_start(const audio_stream_out_t *) { return 0; }
static int out_stop(const audio_stream_out_t *) { return 0; }
static int out_create_mmap_buffer(const audio_stream_out_t *, int32_t,
                                  struct audio_mmap_buffer_info *) {
    return -ENOSYS;
}
static int out_get_mmap_position(const audio_stream_out_t *,
                                 struct audio_mmap_position *) {
    return -ENOSYS;
}
static void out_update_source_metadata(audio_stream_out_t *,
                                       const struct source_metadata *) {}
static int out_set_event_callback(audio_stream_out_t *,
                                  stream_event_callback_t, void *) {
    return 0;
}
static void out_update_source_metadata_v7(audio_stream_out_t *,
                                          const struct source_metadata_v7 *) {}
static int out_get_dual_mono_mode(audio_stream_out_t *,
                                  audio_dual_mono_mode_t *mode) {
    if (mode) *mode = AUDIO_DUAL_MONO_MODE_OFF;
    return 0;
}
static int out_set_dual_mono_mode(audio_stream_out_t *,
                                  const audio_dual_mono_mode_t) {
    return 0;
}
static int out_get_audio_description_mix_level(audio_stream_out_t *,
                                               float *level) {
    if (level) *level = 0.0f;
    return 0;
}
static int out_set_audio_description_mix_level(audio_stream_out_t *, float) {
    return 0;
}
static int out_get_playback_rate_parameters(
        audio_stream_out_t *, audio_playback_rate_t *) {
    return -ENOSYS;
}
static int out_set_playback_rate_parameters(
        audio_stream_out_t *, const audio_playback_rate_t *) {
    return -ENOSYS;
}
static int out_set_latency_mode(audio_stream_out_t *, audio_latency_mode_t) {
    return -ENOSYS;
}
static int out_get_recommended_latency_modes(audio_stream_out_t *,
                                             audio_latency_mode_t *modes,
                                             size_t *num_modes) {
    if (num_modes) *num_modes = 0;
    if (modes) return -ENOSYS;
    return 0;
}
static int out_set_latency_mode_callback(audio_stream_out_t *,
                                         stream_latency_mode_callback_t, void *) {
    return -ENOSYS;
}

/* ---- audio_stream_in methods ---- */
static int in_set_gain(audio_stream_in_t *, float) { return 0; }
static ssize_t in_read(audio_stream_in_t *stream, void *buffer, size_t bytes) {
    dl_stream *s = stream_from_in(stream);
    if (!s->hdr || bytes == 0) return bytes == 0 ? 0 : -ENODEV;
    s->in_standby.store(false, std::memory_order_release);
    /* Mark capture active before waiting so the host bridge publishes the
     * PipeWire source node and feeds audio into the ring. */
    mark_active(s->hdr);
    notify_host(s);
    uint8_t *dst = static_cast<uint8_t *>(buffer);
    size_t remaining = bytes;
    const uint32_t frame = s->hdr->frame_bytes;
    const uint32_t capacity = s->hdr->capacity;
    const uint8_t *data = reinterpret_cast<const uint8_t *>(s->hdr) +
                          DL_AUDIO_HEADER_SIZE;
    int empty_waits = 0;
    while (remaining > 0) {
        uint32_t rp = __atomic_load_n(&s->hdr->read_pos, __ATOMIC_ACQUIRE);
        uint32_t wp = __atomic_load_n(&s->hdr->write_pos, __ATOMIC_ACQUIRE);
        if (__atomic_load_n(&s->hdr->closed, __ATOMIC_ACQUIRE)) {
            return static_cast<ssize_t>(bytes - remaining);
        }
        if (s->in_standby.load(std::memory_order_acquire)) {
            memset(dst, 0, remaining);
            return static_cast<ssize_t>(bytes);
        }
        uint32_t avail = wp - rp;
        if (avail == 0) {
            mark_active(s->hdr);
            /* If the host has no capture data, return silence rather than
             * blocking the record thread (and its shutdown path) forever. */
            if (++empty_waits >= 10) {
                memset(dst, 0, remaining);
                return static_cast<ssize_t>(bytes);
            }
            wait_futex(&s->hdr->write_pos, wp, 20);
            continue;
        }
        empty_waits = 0;
        uint32_t chunk = remaining < avail ? static_cast<uint32_t>(remaining)
                                           : avail;
        chunk -= chunk % frame;
        if (chunk == 0) {
            wait_futex(&s->hdr->write_pos, wp, 20);
            continue;
        }
        uint32_t offset = rp & (capacity - 1);
        uint32_t first = capacity - offset;
        if (first > chunk) first = chunk;
        memcpy(dst, data + offset, first);
        if (chunk > first) memcpy(dst + first, data, chunk - first);
        dst += chunk;
        remaining -= chunk;
        s->frames_read += chunk / frame;
        __atomic_store_n(&s->hdr->read_pos, rp + chunk, __ATOMIC_RELEASE);
    }
    return static_cast<ssize_t>(bytes);
}
static uint32_t in_get_input_frames_lost(audio_stream_in_t *stream) {
    dl_stream *s = stream_from_in(stream);
    return static_cast<uint32_t>(s->input_frames_lost);
}
static int in_get_capture_position(const audio_stream_in_t *stream,
                                   int64_t *frames, int64_t *time_ns) {
    dl_stream *s = stream_from_in(stream);
    if (!frames || !time_ns || !s->hdr) return -EINVAL;
    uint32_t rp = __atomic_load_n(&s->hdr->read_pos, __ATOMIC_ACQUIRE);
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    *frames = rp / s->hdr->frame_bytes;
    *time_ns = static_cast<int64_t>(ts.tv_sec) * 1000000000LL + ts.tv_nsec;
    return 0;
}
static int in_start(const audio_stream_in_t *) { return 0; }
static int in_stop(const audio_stream_in_t *) { return 0; }

/* ---- audio_hw_device methods ---- */
static uint32_t dev_get_supported_devices(const audio_hw_device_t *) {
#if MODULE_SUBMIX
    return AUDIO_DEVICE_OUT_REMOTE_SUBMIX | AUDIO_DEVICE_IN_REMOTE_SUBMIX;
#else
    return AUDIO_DEVICE_OUT_SPEAKER | AUDIO_DEVICE_IN_BUILTIN_MIC;
#endif
}
static int dev_init_check(const audio_hw_device_t *) { return 0; }
static int dev_set_voice_volume(audio_hw_device_t *, float) { return 0; }
static int dev_set_master_volume(audio_hw_device_t *, float) { return -ENOSYS; }
static int dev_get_master_volume(audio_hw_device_t *, float *volume) {
    if (volume) *volume = 1.0f;
    return 0;
}
static int dev_get_master_mute(audio_hw_device_t *dev, bool *mute) {
    if (!mute) return -EINVAL;
    const dl_device *d = reinterpret_cast<const dl_device *>(dev);
    *mute = d->master_mute;
    return 0;
}
static int dev_set_mode(audio_hw_device_t *dev, audio_mode_t mode) {
    dl_device *d = reinterpret_cast<dl_device *>(dev);
    std::lock_guard<std::mutex> guard(d->lock);
    d->mode = mode;
    return 0;
}
static int dev_set_mic_mute(audio_hw_device_t *dev, bool state) {
    dl_device *d = reinterpret_cast<dl_device *>(dev);
    std::lock_guard<std::mutex> guard(d->lock);
    d->mic_mute = state;
    return 0;
}
static int dev_get_mic_mute(const audio_hw_device_t *dev, bool *state) {
    if (!state) return -EINVAL;
    const dl_device *d = reinterpret_cast<const dl_device *>(dev);
    *state = d->mic_mute;
    return 0;
}
static int dev_set_parameters(audio_hw_device_t *, const char *) { return 0; }
static char *dev_get_parameters(const audio_hw_device_t *, const char *) {
    return strdup("");
}
static size_t dev_get_input_buffer_size(const audio_hw_device_t *,
                                        const struct audio_config *config) {
    if (config && config->sample_rate > 0 &&
        config->channel_mask != 0) {
        /* Keep the same 4096-byte ceiling used for streams. */
        return 4096;
    }
    return 4096;
}
static int dev_open_output_stream(audio_hw_device_t *dev,
                                  audio_io_handle_t, audio_devices_t devices,
                                  audio_output_flags_t flags,
                                  struct audio_config *config,
                                  struct audio_stream_out **stream_out,
                                  const char *address) {
    if (!stream_out) return -EINVAL;
    *stream_out = nullptr;
    if (config) {
        config->format = AUDIO_FORMAT_PCM_16_BIT;
        config->channel_mask = AUDIO_CHANNEL_OUT_STEREO;
        config->sample_rate = DL_AUDIO_SAMPLE_RATE;
    }
    dl_stream *s = new (std::nothrow) dl_stream();
    if (!s) return -ENOMEM;
    memset(&s->out, 0, sizeof(s->out));
    s->dev = reinterpret_cast<dl_device *>(dev);
    s->kind = DL_KIND_OUTPUT;
    s->fd = -1;
    s->shared_fd = -1;
    s->address = address ? address : "";
    int fd = open_host_stream(s->kind, s->address.c_str(), devices,
                              static_cast<uint32_t>(flags), nullptr,
                              &s->shared_fd, &s->hdr, &s->mapping,
                              &s->map_size);
    if (fd < 0) {
        delete s;
        return fd;
    }
    s->fd = fd;
    s->ring = reinterpret_cast<uint8_t *>(s->hdr) + DL_AUDIO_HEADER_SIZE;
    auto *common = &s->out.common;
    common->get_sample_rate = common_get_sample_rate;
    common->set_sample_rate = common_set_sample_rate;
    common->get_buffer_size = common_get_buffer_size;
    common->get_channels = common_get_channels;
    common->get_format = common_get_format;
    common->set_format = common_set_format;
    common->standby = common_standby;
    common->dump = common_dump;
    common->get_device = common_get_device;
    common->set_device = common_set_device;
    common->set_parameters = common_set_parameters;
    common->get_parameters = common_get_parameters;
    common->add_audio_effect = common_add_audio_effect;
    common->remove_audio_effect = common_remove_audio_effect;
    s->out.get_latency = out_get_latency;
    s->out.set_volume = out_set_volume;
    s->out.write = out_write;
    s->out.get_render_position = out_get_render_position;
    s->out.get_next_write_timestamp = out_get_next_write_timestamp;
    s->out.set_callback = out_set_callback;
    s->out.pause = out_pause;
    s->out.resume = out_resume;
    s->out.drain = out_drain;
    s->out.flush = out_flush;
    s->out.get_presentation_position = out_get_presentation_position;
    s->out.start = out_start;
    s->out.stop = out_stop;
    s->out.create_mmap_buffer = out_create_mmap_buffer;
    s->out.get_mmap_position = out_get_mmap_position;
    s->out.update_source_metadata = out_update_source_metadata;
    s->out.set_event_callback = out_set_event_callback;
    s->out.update_source_metadata_v7 = out_update_source_metadata_v7;
    s->out.get_dual_mono_mode = out_get_dual_mono_mode;
    s->out.set_dual_mono_mode = out_set_dual_mono_mode;
    s->out.get_audio_description_mix_level =
            out_get_audio_description_mix_level;
    s->out.set_audio_description_mix_level =
            out_set_audio_description_mix_level;
    s->out.get_playback_rate_parameters =
            out_get_playback_rate_parameters;
    s->out.set_playback_rate_parameters =
            out_set_playback_rate_parameters;
    s->out.set_latency_mode = out_set_latency_mode;
    s->out.get_recommended_latency_modes =
            out_get_recommended_latency_modes;
    s->out.set_latency_mode_callback = out_set_latency_mode_callback;
    ALOGI("droidlayer audio: opened output address='%s' devices=0x%x",
          s->address.c_str(), devices);
    *stream_out = &s->out;
    return 0;
}
static void dev_close_output_stream(audio_hw_device_t *,
                                    audio_stream_out_t *stream_out) {
    if (!stream_out) return;
    dl_stream *s = stream_from_out(stream_out);
    close_stream_transport(s);
    ALOGI("droidlayer audio: closed output address='%s'",
          s->address.c_str());
    delete s;
}
static int dev_open_input_stream(audio_hw_device_t *dev, audio_io_handle_t,
                                 audio_devices_t devices,
                                 struct audio_config *config,
                                 struct audio_stream_in **stream_in,
                                 audio_input_flags_t flags,
                                 const char *address,
                                 audio_source_t source) {
    if (!stream_in) return -EINVAL;
    *stream_in = nullptr;
    if (config) {
        config->format = AUDIO_FORMAT_PCM_16_BIT;
        config->channel_mask = AUDIO_CHANNEL_IN_STEREO;
        config->sample_rate = DL_AUDIO_SAMPLE_RATE;
    }
    dl_stream *s = new (std::nothrow) dl_stream();
    if (!s) return -ENOMEM;
    memset(&s->in, 0, sizeof(s->in));
    s->dev = reinterpret_cast<dl_device *>(dev);
    s->kind = DL_KIND_INPUT;
    s->fd = -1;
    s->shared_fd = -1;
    s->address = address ? address : "";
    char host_address[160];
#if MODULE_SUBMIX
    snprintf(host_address, sizeof(host_address), "capture:%s",
             s->address.c_str());
#else
    snprintf(host_address, sizeof(host_address), "mic:%s",
             s->address.c_str());
#endif
    int fd = open_host_stream(s->kind, host_address, devices,
                              static_cast<uint32_t>(flags), nullptr,
                              &s->shared_fd, &s->hdr, &s->mapping,
                              &s->map_size);
    if (fd < 0) {
        delete s;
        return fd;
    }
    s->fd = fd;
    s->ring = reinterpret_cast<uint8_t *>(s->hdr) + DL_AUDIO_HEADER_SIZE;
    auto *common = &s->in.common;
    common->get_sample_rate = common_get_sample_rate;
    common->set_sample_rate = common_set_sample_rate;
    common->get_buffer_size = common_get_buffer_size;
    common->get_channels = common_get_channels;
    common->get_format = common_get_format;
    common->set_format = common_set_format;
    common->standby = common_standby;
    common->dump = common_dump;
    common->get_device = common_get_device;
    common->set_device = common_set_device;
    common->set_parameters = common_set_parameters;
    common->get_parameters = common_get_parameters;
    common->add_audio_effect = common_add_audio_effect;
    common->remove_audio_effect = common_remove_audio_effect;
    s->in.set_gain = in_set_gain;
    s->in.read = in_read;
    s->in.get_input_frames_lost = in_get_input_frames_lost;
    s->in.get_capture_position = in_get_capture_position;
    s->in.start = in_start;
    s->in.stop = in_stop;
    ALOGI("droidlayer audio: opened input address='%s' devices=0x%x source=%d",
          host_address, devices, static_cast<int>(source));
    *stream_in = &s->in;
    return 0;
}
static void dev_close_input_stream(audio_hw_device_t *,
                                   audio_stream_in_t *stream_in) {
    if (!stream_in) return;
    dl_stream *s = stream_from_in(stream_in);
    close_stream_transport(s);
    ALOGI("droidlayer audio: closed input address='%s'",
          s->address.c_str());
    delete s;
}
static int dev_get_microphones(const audio_hw_device_t *,
                               struct audio_microphone_characteristic_t *array,
                               size_t *mic_count) {
    if (!mic_count) return -EINVAL;
    if (array && *mic_count > 0) {
        memset(array, 0, sizeof(array[0]));
        strncpy(array[0].device_id, "droidlayer-mic",
                sizeof(array[0].device_id) - 1);
        array[0].device = AUDIO_DEVICE_IN_BUILTIN_MIC;
        array[0].channel_mapping[0] = AUDIO_MICROPHONE_CHANNEL_MAPPING_DIRECT;
        *mic_count = 1;
        return 0;
    }
    *mic_count = 1;
    return 0;
}
static int dev_dump(const audio_hw_device_t *, int fd) {
    const char *text = "droidlayer audio hw device\n";
    ssize_t ignored = write(fd, text, strlen(text));
    (void)ignored;
    return 0;
}
static int dev_set_master_mute(audio_hw_device_t *dev, bool mute) {
    dl_device *d = reinterpret_cast<dl_device *>(dev);
    std::lock_guard<std::mutex> guard(d->lock);
    d->master_mute = mute;
    return 0;
}
static int dev_create_audio_patch(audio_hw_device_t *, unsigned int,
                                  const struct audio_port_config *,
                                  unsigned int,
                                  const struct audio_port_config *,
                                  audio_patch_handle_t *handle) {
    if (handle) *handle = 1;
    return 0;
}
static int dev_release_audio_patch(audio_hw_device_t *,
                                   audio_patch_handle_t) { return 0; }
static int dev_get_audio_port(audio_hw_device_t *, struct audio_port *) {
    return -ENOSYS;
}
static int dev_set_audio_port_config(audio_hw_device_t *,
                                     const struct audio_port_config *) {
    return 0;
}
static int dev_add_device_effect(audio_hw_device_t *, audio_port_handle_t,
                                 effect_handle_t) { return 0; }
static int dev_remove_device_effect(audio_hw_device_t *, audio_port_handle_t,
                                    effect_handle_t) { return 0; }
static int dev_get_audio_port_v7(audio_hw_device_t *, struct audio_port_v7 *) {
    return -ENOSYS;
}
static int dev_set_device_connected_state_v7(audio_hw_device_t *,
                                             struct audio_port_v7 *, bool) {
    return 0;
}

static int dev_close(hw_device_t *device) {
    if (!device) return 0;
    dl_device *d = reinterpret_cast<dl_device *>(
            reinterpret_cast<uint8_t *>(device) -
            offsetof(dl_device, hw));
    delete d;
    return 0;
}

static int module_open(const hw_module_t *module, const char *,
                       hw_device_t **device) {
    if (!module || !device) return -EINVAL;
    dl_device *d = new (std::nothrow) dl_device();
    if (!d) return -ENOMEM;
    memset(&d->hw, 0, sizeof(d->hw));
    d->mode = AUDIO_MODE_NORMAL;
    d->hw.common.tag = HARDWARE_DEVICE_TAG;
    d->hw.common.version = AUDIO_DEVICE_API_VERSION_3_2;
    d->hw.common.module = const_cast<hw_module_t *>(module);
    d->hw.common.close = dev_close;
    d->hw.get_supported_devices = dev_get_supported_devices;
    d->hw.init_check = dev_init_check;
    d->hw.set_voice_volume = dev_set_voice_volume;
    d->hw.set_master_volume = dev_set_master_volume;
    d->hw.get_master_volume = dev_get_master_volume;
    d->hw.set_mode = dev_set_mode;
    d->hw.set_mic_mute = dev_set_mic_mute;
    d->hw.get_mic_mute = dev_get_mic_mute;
    d->hw.set_parameters = dev_set_parameters;
    d->hw.get_parameters = dev_get_parameters;
    d->hw.get_input_buffer_size = dev_get_input_buffer_size;
    d->hw.open_output_stream = dev_open_output_stream;
    d->hw.close_output_stream = dev_close_output_stream;
    d->hw.open_input_stream = dev_open_input_stream;
    d->hw.close_input_stream = dev_close_input_stream;
    d->hw.get_microphones = dev_get_microphones;
    d->hw.dump = dev_dump;
    d->hw.set_master_mute = dev_set_master_mute;
    d->hw.get_master_mute = dev_get_master_mute;
    d->hw.create_audio_patch = dev_create_audio_patch;
    d->hw.release_audio_patch = dev_release_audio_patch;
    d->hw.get_audio_port = dev_get_audio_port;
    d->hw.set_audio_port_config = dev_set_audio_port_config;
    d->hw.add_device_effect = dev_add_device_effect;
    d->hw.remove_device_effect = dev_remove_device_effect;
    d->hw.get_audio_port_v7 = dev_get_audio_port_v7;
    d->hw.set_device_connected_state_v7 = dev_set_device_connected_state_v7;
    *device = &d->hw.common;
    return 0;
}

static struct hw_module_methods_t module_methods = {
    .open = module_open,
};

} // namespace

extern "C" __attribute__((visibility("default")))
struct audio_module HAL_MODULE_INFO_SYM = {
    .common = {
        .tag = HARDWARE_MODULE_TAG,
        .module_api_version = AUDIO_MODULE_API_VERSION_0_1,
        .hal_api_version = HARDWARE_HAL_API_VERSION,
        .id = AUDIO_HARDWARE_MODULE_ID,
        .name = "DroidLayer PipeWire Audio HAL",
        .author = "DroidLayer",
        .methods = &module_methods,
        .dso = nullptr,
        .reserved = {},
    },
};
