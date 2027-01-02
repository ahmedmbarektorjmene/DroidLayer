/* DroidLayer host audio bridge: Android audio HAL streams <-> PipeWire.
 *
 * The guest audio HAL connects to a Unix socket inside the sandbox. For each
 * opened Android output or input stream this bridge allocates a memfd shared
 * ring, passes it back over SCM_RIGHTS, and publishes one PipeWire stream per
 * Android stream. PCM samples cross the guest/host boundary only through the
 * shared memfd ring (no PCM over the control socket); the bridge feeds the
 * ring directly to/from the PipeWire stream buffers.
 *
 * Per-application streams are named from the AudioPolicy dynamic mix address
 * encoded by the guest routing manager (app.<uid>.<package>). Each stream is
 * an ordinary PipeWire client node, so WirePlumber/PipeWire tools can identify
 * the app, change its volume/mute immediately, and move it between devices.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <linux/futex.h>
#include <poll.h>
#include <signal.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#include <pipewire/pipewire.h>
#include <spa/param/audio/format-utils.h>
#include <spa/utils/result.h>

#include "audio_ring.h"

struct bridge;

struct audio_stream {
    struct bridge *bridge;
    struct pw_stream *pw;
    struct spa_hook stream_listener;
    struct spa_source *client_source;
    int control_fd;
    int memfd;
    void *mapping;
    size_t map_size;
    struct dl_ring_header *hdr;
    uint8_t *ring;
    uint32_t kind;
    uint32_t capacity;
    uint32_t frame_bytes;
    uint32_t rate;
    uint32_t channels;
    char address[128];
    char node_name[256];
    char node_description[256];
    uint64_t dropped_frames;
    bool closing;
    struct audio_stream *next;
};

struct bridge {
    struct pw_main_loop *main_loop;
    struct pw_context *context;
    struct pw_core *core;
    struct spa_hook core_listener;
    struct spa_source *listen_source;
    struct spa_source *signal_source;
    struct spa_source *activity_source;
    int listen_fd;
    const char *socket_path;
    struct audio_stream *streams;
};

static void log_msg(const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    fprintf(stderr, "droidlayer-audio-bridge: ");
    vfprintf(stderr, fmt, ap);
    fputc('\n', stderr);
    fflush(stderr);
    va_end(ap);
}

static void wake_futex(uint32_t *addr) {
    syscall(SYS_futex, addr, FUTEX_WAKE, INT_MAX, NULL, NULL, 0);
}

static void ring_signal_guest(struct audio_stream *s) {
    wake_futex(&s->hdr->write_pos);
}

static bool send_open_response(int fd, const struct dl_open_response *resp,
                               int memfd) {
    struct iovec iov = { .iov_base = (void *)resp, .iov_len = sizeof(*resp) };
    char cbuf[CMSG_SPACE(sizeof(int))];
    memset(cbuf, 0, sizeof(cbuf));
    struct msghdr msg;
    memset(&msg, 0, sizeof(msg));
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cbuf;
    msg.msg_controllen = sizeof(cbuf);
    struct cmsghdr *c = CMSG_FIRSTHDR(&msg);
    c->cmsg_level = SOL_SOCKET;
    c->cmsg_type = SCM_RIGHTS;
    c->cmsg_len = CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(c), &memfd, sizeof(int));
    ssize_t n = sendmsg(fd, &msg, MSG_NOSIGNAL);
    if (n < 0 && errno == EINTR) {
        n = sendmsg(fd, &msg, MSG_NOSIGNAL);
    }
    return n == (ssize_t)sizeof(*resp);
}

static const char *sanitize_token(const char *src, char *dst, size_t dst_size) {
    size_t j = 0;
    for (size_t i = 0; src[i] && j + 1 < dst_size; ++i) {
        unsigned char c = (unsigned char)src[i];
        if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
            (c >= '0' && c <= '9') || c == '-' || c == '_' || c == '.') {
            dst[j++] = (char)c;
        } else {
            if (j + 4 >= dst_size) break;
            dst[j++] = '_';
        }
    }
    dst[j] = '\0';
    return dst;
}

/* Address conventions produced by the guest audio HAL/routing manager:
 *   output app:  "u<base36 uid>.<app label>"
 *   input app:   "r<base36 uid>.<app label>" (wrapped as "capture:r<uid>.<label>")
 *   primary:     "" / "system" for playback, "mic:<...>" for microphone.
 * The suffix is the human-readable application label, which becomes the
 * PipeWire node description; the uid keeps addresses and node names unique.
 */
static void derive_stream_identity(struct audio_stream *s) {
    char label[160];
    char token[160];
    int uid = -1;
    const char *raw = s->address;
    const char *prefix = NULL;
    if (s->kind == DL_KIND_INPUT && strncmp(raw, "mic:", 4) == 0) {
        prefix = "mic";
        raw += 4;
    } else if (s->kind == DL_KIND_INPUT && strncmp(raw, "capture:", 8) == 0) {
        prefix = "capture";
        raw += 8;
    }
    bool legacy_app = strncmp(raw, "app.", 4) == 0;
    bool short_app = (raw[0] == 'u' || raw[0] == 'r') &&
                     raw[1] != '\0' && raw[1] != '.';
    label[0] = '\0';
    if (short_app || legacy_app) {
        const char *rest = short_app ? raw + 1 : raw + 4;
        const char *dot = strchr(rest, '.');
        if (dot && dot > rest) {
            char uidbuf[16];
            size_t ulen = (size_t)(dot - rest);
            if (ulen < sizeof(uidbuf)) {
                memcpy(uidbuf, rest, ulen);
                uidbuf[ulen] = '\0';
                char *end = NULL;
                int base = short_app ? 36 : 10;
                long parsed = strtol(uidbuf, &end, base);
                if (end && *end == '\0' && parsed >= 0 && parsed <= 2000000000L) {
                    uid = (int)parsed;
                    snprintf(label, sizeof(label), "%s", dot + 1);
                }
            }
        }
    }
    if (uid < 0) {
        if (prefix && strcmp(prefix, "mic") == 0 && raw[0] == '\0') {
            snprintf(label, sizeof(label), "Android Microphone");
        } else if (prefix) {
            snprintf(label, sizeof(label), "%s", raw[0] ? raw : prefix);
        } else if (raw[0] && strcmp(raw, "system") != 0) {
            snprintf(label, sizeof(label), "%s", raw);
        } else {
            snprintf(label, sizeof(label), "%s",
                     s->kind == DL_KIND_OUTPUT ? "Android System Output" :
                                                 "Android Microphone");
        }
    }
    if (label[0] == '\0') {
        snprintf(label, sizeof(label), "%s",
                 s->kind == DL_KIND_OUTPUT ? "Android Output" : "Android Input");
    }
    if (uid >= 0) {
        sanitize_token(label, token, sizeof(token));
        if (token[0] == '\0') snprintf(token, sizeof(token), "app");
        snprintf(s->node_name, sizeof(s->node_name), "droidlayer.%s.%d.%s",
                 token, uid, s->kind == DL_KIND_OUTPUT ? "output" : "input");
        /* Host tools display only the application name, never the package. */
        snprintf(s->node_description, sizeof(s->node_description), "%s", label);
    } else if (strcmp(label, "Android System Output") == 0 ||
               strcmp(label, "Android Microphone") == 0 ||
               strcmp(label, "system") == 0) {
        snprintf(s->node_name, sizeof(s->node_name), "droidlayer.system.%s",
                 s->kind == DL_KIND_OUTPUT ? "output" : "input");
        snprintf(s->node_description, sizeof(s->node_description), "%s",
                 s->kind == DL_KIND_OUTPUT ? "Android System Output" :
                                             "Android Microphone");
    } else {
        sanitize_token(label, token, sizeof(token));
        if (token[0] == '\0') snprintf(token, sizeof(token), "android");
        snprintf(s->node_name, sizeof(s->node_name), "droidlayer.%s.%s", token,
                 s->kind == DL_KIND_OUTPUT ? "output" : "input");
        snprintf(s->node_description, sizeof(s->node_description), "%s", label);
    }
}

static void stream_destroy(struct audio_stream *s);

static void on_stream_state_changed(void *data, enum pw_stream_state old,
                                    enum pw_stream_state state,
                                    const char *error) {
    struct audio_stream *s = data;
    (void)old;
    if (state == PW_STREAM_STATE_ERROR) {
        log_msg("stream %s error: %s", s->node_name, error ? error : "?");
    } else if (state == PW_STREAM_STATE_STREAMING) {
        log_msg("stream %s streaming (%s)", s->node_name,
                s->kind == DL_KIND_OUTPUT ? "playback" : "capture");
    } else if (state == PW_STREAM_STATE_PAUSED) {
        log_msg("stream %s paused", s->node_name);
    }
}

static void on_stream_process(void *data) {
    struct audio_stream *s = data;
    if (!s->hdr || s->closing) return;
    struct pw_buffer *b = pw_stream_dequeue_buffer(s->pw);
    if (!b) return;
    struct spa_buffer *buf = b->buffer;
    if (!buf || buf->n_datas == 0 || !buf->datas[0].data) {
        pw_stream_queue_buffer(s->pw, b);
        return;
    }
    struct spa_data *d = &buf->datas[0];
    uint32_t max_bytes = d->maxsize;
    const uint32_t frame = s->frame_bytes;
    max_bytes -= max_bytes % frame;
    if (max_bytes == 0) {
        pw_stream_queue_buffer(s->pw, b);
        return;
    }
    uint32_t frames = max_bytes / frame;
    if (b->requested && b->requested < frames) {
        frames = (uint32_t)b->requested;
    }
    /* Never pull huge chunks out of the ring at once: keep the host-side
     * latency bounded even if PipeWire reports a large maximum buffer. */
    if (frames > 1024) frames = 1024;
    if (frames == 0) frames = 1;
    uint32_t target = frames * frame;
    uint8_t *dst = (uint8_t *)d->data;
    struct dl_ring_header *hdr = s->hdr;
    uint32_t cap = s->capacity;

    if (s->kind == DL_KIND_OUTPUT) {
        /* Android playback -> PipeWire playback. */
        uint32_t wp = __atomic_load_n(&hdr->write_pos, __ATOMIC_ACQUIRE);
        uint32_t rp = __atomic_load_n(&hdr->read_pos, __ATOMIC_RELAXED);
        uint32_t avail = wp - rp;
        uint32_t take = avail < target ? avail : target;
        take -= take % frame;
        uint32_t copied = 0;
        while (copied < take) {
            uint32_t off = (rp + copied) & (cap - 1);
            uint32_t first = cap - off;
            uint32_t remaining = take - copied;
            if (first > remaining) first = remaining;
            memcpy(dst + copied, s->ring + off, first);
            copied += first;
        }
        if (take < target) {
            memset(dst + take, 0, target - take);
        }
        if (take > 0) {
            __atomic_store_n(&hdr->read_pos, rp + take, __ATOMIC_RELEASE);
            wake_futex(&hdr->read_pos);
        }
        d->chunk->offset = 0;
        d->chunk->stride = (int32_t)frame;
        d->chunk->size = target;
        b->size = target / frame;
        pw_stream_queue_buffer(s->pw, b);
    } else {
        /* PipeWire capture -> Android microphone. */
        uint32_t size = d->chunk && d->chunk->size ? d->chunk->size : target;
        if (size > max_bytes) size = max_bytes;
        size -= size % frame;
        uint32_t offset = d->chunk ? d->chunk->offset : 0;
        const uint8_t *src = (const uint8_t *)d->data + offset;
        uint32_t rp = __atomic_load_n(&hdr->read_pos, __ATOMIC_ACQUIRE);
        uint32_t wp = __atomic_load_n(&hdr->write_pos, __ATOMIC_RELAXED);
        uint32_t used = wp - rp;
        if (used >= cap) {
            /* Guest input fell behind: drop the oldest frames. */
            uint32_t drop = used - cap + size;
            drop -= drop % frame;
            if (drop > used) drop = used;
            __atomic_store_n(&hdr->read_pos, rp + drop, __ATOMIC_RELEASE);
            rp += drop;
            s->dropped_frames += drop / frame;
            used = wp - rp;
        }
        uint32_t space = cap - used;
        uint32_t take = size < space ? size : space;
        take -= take % frame;
        uint32_t copied = 0;
        while (copied < take) {
            uint32_t off = (wp + copied) & (cap - 1);
            uint32_t first = cap - off;
            uint32_t remaining = take - copied;
            if (first > remaining) first = remaining;
            memcpy(s->ring + off, src + copied, first);
            copied += first;
        }
        if (take < size) s->dropped_frames += (size - take) / frame;
        if (take > 0) {
            __atomic_store_n(&hdr->write_pos, wp + take, __ATOMIC_RELEASE);
            ring_signal_guest(s);
        }
        pw_stream_queue_buffer(s->pw, b);
    }
}

static const struct pw_stream_events STREAM_EVENTS = {
    PW_VERSION_STREAM_EVENTS,
    .state_changed = on_stream_state_changed,
    .process = on_stream_process,
};

/* Publish the PipeWire node for a stream that the Android side is actively
 * using. The transport (ring + control socket) stays open while the Android
 * AudioPolicy mix is registered, but silent apps create no host stream. */
static void publish_stream(struct audio_stream *s) {
    if (!s || s->pw || s->closing || !s->hdr) return;
    struct bridge *bridge = s->bridge;
    const char *label = s->node_description;
    struct pw_properties *props = pw_properties_new(
            PW_KEY_MEDIA_TYPE, "Audio",
            PW_KEY_MEDIA_CATEGORY, s->kind == DL_KIND_OUTPUT ? "Playback" : "Capture",
            PW_KEY_MEDIA_ROLE, s->kind == DL_KIND_OUTPUT ? "Music" : "Communication",
            PW_KEY_MEDIA_NAME, label,
            PW_KEY_APP_NAME, label,
            PW_KEY_NODE_NAME, s->node_name,
            PW_KEY_NODE_DESCRIPTION, label,
            PW_KEY_NODE_NICK, label,
            PW_KEY_NODE_LATENCY, "256/48000",
            PW_KEY_NODE_RATE, "1/48000",
            NULL);
    if (!props) return;
    pw_properties_set(props, "application.process.user", "droidlayer");
    pw_properties_set(props, "droidlayer.audio.address", s->address);
    pw_properties_set(props, "droidlayer.audio.app", label);

    s->pw = pw_stream_new(bridge->core, s->node_name, props);
    if (!s->pw) {
        pw_properties_free(props);
        return;
    }
    pw_stream_add_listener(s->pw, &s->stream_listener, &STREAM_EVENTS, s);

    struct spa_audio_info_raw info = SPA_AUDIO_INFO_RAW_INIT(
            .format = SPA_AUDIO_FORMAT_S16,
            .rate = s->rate,
            .channels = s->channels,
            .position = { SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR });
    uint8_t pod_buffer[512];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(pod_buffer, sizeof(pod_buffer));
    const struct spa_pod *params[1];
    params[0] = spa_format_audio_raw_build(&b, SPA_PARAM_EnumFormat, &info);
    enum pw_direction direction = s->kind == DL_KIND_OUTPUT ?
            PW_DIRECTION_OUTPUT : PW_DIRECTION_INPUT;
    enum pw_stream_flags flags = PW_STREAM_FLAG_AUTOCONNECT |
                                 PW_STREAM_FLAG_MAP_BUFFERS;
    int rc = pw_stream_connect(s->pw, direction, PW_ID_ANY, flags, params, 1);
    if (rc < 0) {
        log_msg("failed to publish %s stream %s: %s",
                s->kind == DL_KIND_OUTPUT ? "playback" : "capture",
                s->node_name, strerror(-rc));
        pw_stream_destroy(s->pw);
        s->pw = NULL;
        return;
    }
    log_msg("published %s stream %s (%s)",
            s->kind == DL_KIND_OUTPUT ? "playback" : "capture",
            s->node_name, label);
}

static void unpublish_stream(struct audio_stream *s) {
    if (!s || !s->pw) return;
    log_msg("unpublished idle stream %s (%s)", s->node_name,
            s->node_description);
    pw_stream_destroy(s->pw);
    s->pw = NULL;
}

static void stream_destroy(struct audio_stream *s) {
    if (!s) return;
    if (s->closing) return;
    s->closing = true;
    log_msg("closing stream %s (%s)", s->node_name, s->node_description);
    if (s->hdr) {
        __atomic_store_n(&s->hdr->closed, 1, __ATOMIC_RELEASE);
        wake_futex(&s->hdr->write_pos);
        wake_futex(&s->hdr->read_pos);
    }
    struct bridge *bridge = s->bridge;
    if (bridge) {
        struct audio_stream **pp = &bridge->streams;
        while (*pp) {
            if (*pp == s) {
                *pp = s->next;
                break;
            }
            pp = &(*pp)->next;
        }
    }
    if (s->pw) {
        pw_stream_destroy(s->pw);
        s->pw = NULL;
    }
    if (s->client_source && bridge && bridge->main_loop) {
        struct pw_loop *loop = pw_main_loop_get_loop(bridge->main_loop);
        pw_loop_destroy_source(loop, s->client_source);
        s->client_source = NULL;
    }
    if (s->mapping && s->mapping != MAP_FAILED) munmap(s->mapping, s->map_size);
    if (s->memfd >= 0) close(s->memfd);
    if (s->control_fd >= 0) close(s->control_fd);
    free(s);
}

static uint64_t monotonic_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

static void on_activity_timer(void *data, uint64_t expirations) {
    (void)expirations;
    struct bridge *bridge = data;
    uint64_t now = monotonic_ns();
    for (struct audio_stream *s = bridge->streams; s; s = s->next) {
        if (!s->hdr || s->closing) continue;
        uint64_t last = __atomic_load_n(&s->hdr->last_active_ns,
                                        __ATOMIC_ACQUIRE);
        bool active = last != 0 && now >= last &&
                      now - last <= DL_AUDIO_IDLE_NS;
        if (active && !s->pw) {
            publish_stream(s);
        } else if (!active && s->pw) {
            unpublish_stream(s);
        }
    }
}

static void on_client_io(void *data, int fd, uint32_t mask) {
    struct audio_stream *s = data;
    (void)mask;
    char buf[64];
    for (;;) {
        ssize_t n = recv(fd, buf, sizeof(buf), MSG_DONTWAIT);
        if (n > 0) {
            /* The guest HAL sends a wake byte as soon as an active stream
             * needs a PipeWire node; publish without waiting for the timer. */
            if (!s->pw && !s->closing && s->hdr) {
                uint64_t last = __atomic_load_n(&s->hdr->last_active_ns,
                                                __ATOMIC_ACQUIRE);
                uint64_t now = monotonic_ns();
                if (last != 0 && now >= last &&
                    now - last <= DL_AUDIO_IDLE_NS) {
                    publish_stream(s);
                }
            }
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return;
        /* EOF or error: the guest HAL closed this stream. */
        stream_destroy(s);
        return;
    }
}

static int create_stream(struct bridge *bridge, int client_fd,
                         const struct dl_open_request *req) {
    if (req->kind != DL_KIND_OUTPUT && req->kind != DL_KIND_INPUT) {
        return -EINVAL;
    }
    if (req->sample_rate == 0 || req->sample_rate > 192000) {
        return -EINVAL;
    }
    struct audio_stream *s = calloc(1, sizeof(*s));
    if (!s) return -ENOMEM;
    s->bridge = bridge;
    s->control_fd = client_fd;
    s->memfd = -1;
    s->kind = req->kind;
    s->rate = DL_AUDIO_SAMPLE_RATE;
    s->channels = DL_AUDIO_CHANNELS;
    s->frame_bytes = DL_AUDIO_FRAME_BYTES;
    s->capacity = DL_AUDIO_RING_CAPACITY;
    snprintf(s->address, sizeof(s->address), "%s", req->address);
    derive_stream_identity(s);

    s->memfd = memfd_create("droidlayer-audio-ring", MFD_CLOEXEC | MFD_ALLOW_SEALING);
    if (s->memfd < 0) {
        int e = -errno;
        free(s);
        return e;
    }
    s->map_size = DL_AUDIO_HEADER_SIZE + s->capacity;
    if (ftruncate(s->memfd, (off_t)s->map_size) != 0) {
        int e = -errno;
        close(s->memfd);
        free(s);
        return e;
    }
    s->mapping = mmap(NULL, s->map_size, PROT_READ | PROT_WRITE, MAP_SHARED,
                      s->memfd, 0);
    if (s->mapping == MAP_FAILED) {
        int e = -errno;
        close(s->memfd);
        free(s);
        return e;
    }
    s->hdr = (struct dl_ring_header *)s->mapping;
    memset(s->hdr, 0, DL_AUDIO_HEADER_SIZE);
    s->hdr->magic = DL_AUDIO_MAGIC;
    s->hdr->kind = s->kind;
    s->hdr->capacity = s->capacity;
    s->hdr->frame_bytes = s->frame_bytes;
    s->hdr->sample_rate = s->rate;
    s->hdr->channels = s->channels;
    s->ring = (uint8_t *)s->mapping + DL_AUDIO_HEADER_SIZE;

    struct dl_open_response resp = {
        .magic = DL_AUDIO_MAGIC,
        .status = 0,
        .data_offset = DL_AUDIO_HEADER_SIZE,
        .capacity = s->capacity,
        .sample_rate = s->rate,
        .channels = s->channels,
        .frame_bytes = s->frame_bytes,
    };
    if (!send_open_response(client_fd, &resp, s->memfd)) {
        stream_destroy(s);
        return -EIO;
    }
    /* Insert into the list before adding the control-fd source. */
    s->next = bridge->streams;
    bridge->streams = s;
    struct pw_loop *loop = pw_main_loop_get_loop(bridge->main_loop);
    s->client_source = pw_loop_add_io(loop, client_fd, SPA_IO_IN, false,
                                      on_client_io, s);
    if (!s->client_source) {
        stream_destroy(s);
        return -ENOMEM;
    }
    log_msg("opened %s transport %s (%s)",
            s->kind == DL_KIND_OUTPUT ? "playback" : "capture",
            s->node_name, s->address);
    return 0;
}

static void on_accept(void *data, int fd, uint32_t mask) {
    struct bridge *bridge = data;
    (void)fd;
    (void)mask;
    for (;;) {
        int cfd = accept4(bridge->listen_fd, NULL, NULL, SOCK_CLOEXEC);
        if (cfd < 0) {
            if (errno == EINTR) continue;
            if (errno == EAGAIN || errno == EWOULDBLOCK) return;
            return;
        }
        struct timeval tv = { .tv_sec = 2, .tv_usec = 0 };
        setsockopt(cfd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
        struct dl_open_request req;
        size_t got = 0;
        while (got < sizeof(req)) {
            ssize_t n = recv(cfd, (uint8_t *)&req + got, sizeof(req) - got, 0);
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0) break;
            got += (size_t)n;
        }
        if (got != sizeof(req) || req.magic != DL_AUDIO_MAGIC ||
            req.version != DL_AUDIO_PROTO_VERSION) {
            struct dl_open_response err = {
                .magic = DL_AUDIO_MAGIC,
                .status = -EPROTO,
                .data_offset = 0,
            };
            (void)send(cfd, &err, sizeof(err), MSG_NOSIGNAL);
            close(cfd);
            continue;
        }
        setsockopt(cfd, SOL_SOCKET, SO_RCVTIMEO, &(struct timeval){0, 0},
                   sizeof(struct timeval));
        int rc = create_stream(bridge, cfd, &req);
        if (rc < 0) {
            log_msg("failed to open stream kind=%u address='%s': %s",
                    req.kind, req.address, strerror(-rc));
            struct dl_open_response err = {
                .magic = DL_AUDIO_MAGIC,
                .status = rc,
                .data_offset = 0,
            };
            (void)send(cfd, &err, sizeof(err), MSG_NOSIGNAL);
            close(cfd);
        }
    }
}

static void on_core_error(void *data, uint32_t id, int seq, int res,
                          const char *message) {
    struct bridge *bridge = data;
    (void)id; (void)seq;
    log_msg("PipeWire core error %d: %s", res, message ? message : "?");
    pw_main_loop_quit(bridge->main_loop);
}

static const struct pw_core_events CORE_EVENTS = {
    PW_VERSION_CORE_EVENTS,
    .error = on_core_error,
};

static void on_signal(void *data, int signal_number) {
    (void)signal_number;
    struct bridge *bridge = data;
    pw_main_loop_quit(bridge->main_loop);
}

int main(int argc, char **argv) {
    const char *socket_path = DL_AUDIO_SOCKET;
    for (int i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "--socket") == 0 && i + 1 < argc) {
            socket_path = argv[++i];
        } else if (strcmp(argv[i], "--version") == 0) {
            puts("droidlayer-audio-bridge 1");
            return 0;
        } else {
            fprintf(stderr, "usage: droidlayer-audio-bridge [--socket PATH]\n");
            return 2;
        }
    }
    struct bridge bridge;
    memset(&bridge, 0, sizeof(bridge));
    bridge.socket_path = socket_path;
    bridge.listen_fd = -1;
    pw_init(NULL, NULL);
    bridge.main_loop = pw_main_loop_new(NULL);
    if (!bridge.main_loop) {
        log_msg("cannot create PipeWire main loop");
        return 1;
    }
    struct pw_loop *loop = pw_main_loop_get_loop(bridge.main_loop);
    bridge.signal_source = pw_loop_add_signal(loop, SIGTERM, on_signal, &bridge);
    pw_loop_add_signal(loop, SIGINT, on_signal, &bridge);
    bridge.context = pw_context_new(loop, NULL, 0);
    if (!bridge.context) {
        log_msg("cannot create PipeWire context: %s", strerror(errno));
        return 1;
    }
    bridge.core = pw_context_connect(bridge.context, NULL, 0);
    if (!bridge.core) {
        log_msg("cannot connect to PipeWire: %s", strerror(errno));
        return 1;
    }
    pw_core_add_listener(bridge.core, &bridge.core_listener, &CORE_EVENTS, &bridge);

    if (strlen(socket_path) >= sizeof(((struct sockaddr_un *)0)->sun_path)) {
        log_msg("socket path too long: %s", socket_path);
        return 1;
    }
    unlink(socket_path);
    bridge.listen_fd = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
    if (bridge.listen_fd < 0) {
        log_msg("socket: %s", strerror(errno));
        return 1;
    }
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strncpy(addr.sun_path, socket_path, sizeof(addr.sun_path) - 1);
    if (bind(bridge.listen_fd, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
        log_msg("bind %s: %s", socket_path, strerror(errno));
        return 1;
    }
    chmod(socket_path, 0666);
    if (listen(bridge.listen_fd, 32) != 0) {
        log_msg("listen %s: %s", socket_path, strerror(errno));
        return 1;
    }
    bridge.listen_source = pw_loop_add_io(loop, bridge.listen_fd, SPA_IO_IN, false,
                                          on_accept, &bridge);
    if (!bridge.listen_source) {
        log_msg("cannot watch audio socket");
        return 1;
    }
    bridge.activity_source = pw_loop_add_timer(loop, on_activity_timer, &bridge);
    if (!bridge.activity_source) {
        log_msg("cannot create audio activity timer");
        return 1;
    }
    struct timespec activity_interval = { .tv_sec = 0, .tv_nsec = 20 * 1000 * 1000 };
    pw_loop_update_timer(loop, bridge.activity_source, &activity_interval,
                         &activity_interval, false);
    log_msg("listening on %s", socket_path);
    pw_main_loop_run(bridge.main_loop);

    while (bridge.streams) stream_destroy(bridge.streams);
    if (bridge.activity_source) pw_loop_destroy_source(loop, bridge.activity_source);
    if (bridge.listen_source) pw_loop_destroy_source(loop, bridge.listen_source);
    if (bridge.listen_fd >= 0) close(bridge.listen_fd);
    unlink(socket_path);
    if (bridge.core) pw_core_disconnect(bridge.core);
    if (bridge.context) pw_context_destroy(bridge.context);
    if (bridge.main_loop) pw_main_loop_destroy(bridge.main_loop);
    pw_deinit();
    return 0;
}
