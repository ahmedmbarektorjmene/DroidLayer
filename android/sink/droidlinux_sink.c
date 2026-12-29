/*
 * Native guest virtual-display frame sink for Android-Linux.
 *
 * Receives an acquired Android HardwareBuffer from the system_server
 * ImageReader sink, extracts the mapper dma-buf fd and shared metadata, and
 * forwards a DisplayFrameMessage + fd to the per-display host Wayland
 * presenter over a SOCK_SEQPACKET socket. Holds the Java Image until the
 * presenter acknowledges release.
 */
#define _GNU_SOURCE
#include <jni.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define CB_HANDLE_MAGIC 0xABFABF05u
#define CB_NUM_FDS 2
#define CB_NUM_INTS 17
#define CB_OFF_MAGIC 36
#define CB_OFF_FORMAT 44
#define CB_OFF_DRM_FORMAT 48
#define CB_OFF_STRIDE 64
#define CB_OFF_BUFFER_SIZE 56
#define META_MAGIC 0x4d455441u
#define META_VERSION 2u
#define META_SLOTS 32
#define META_SLOT_SIZE 1024
#define META_SLOTS_OFFSET 256
#define META_PAGE_SIZE (META_SLOTS_OFFSET + META_SLOTS * META_SLOT_SIZE)

#define DISPLAY_FRAME_MAGIC 0x46444c41u
#define DISPLAY_FRAME_VERSION 1u
#define DISPLAY_ACK_MAGIC 0x4b434144u
#define DISPLAY_ACK_VERSION 1u

typedef struct native_handle_compat {
    int version;
    int numFds;
    int numInts;
    int data[0];
} native_handle_compat;

typedef struct __attribute__((packed)) SharedMetadataPageCompat {
    uint32_t magic;
    uint32_t version;
    uint32_t slotLength[META_SLOTS];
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
} SharedMetadataPageCompat;

typedef struct DisplayFrameMessage {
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
} DisplayFrameMessage;

typedef struct DisplayAckMessage {
    uint64_t seq;
    uint32_t magic;
    uint32_t version;
} DisplayAckMessage;

typedef struct SinkContext {
    int listenFd;
    int clientFd;
    char path[108];
    uint64_t seq;
} SinkContext;

static void* (*g_fromHardwareBuffer)(JNIEnv*, jobject);
static const native_handle_compat* (*g_getNativeHandle)(void*);
static void* g_androidLib;
static void* g_nativeWindowLib;

static void sink_log(const char* msg) {
    fprintf(stderr, "droidlinux-sink: %s\n", msg);
    fflush(stderr);
}

static int load_symbols(void) {
    if (g_fromHardwareBuffer && g_getNativeHandle) return 0;
    if (!g_androidLib) g_androidLib = dlopen("libandroid.so", RTLD_NOW | RTLD_GLOBAL);
    if (!g_nativeWindowLib) g_nativeWindowLib = dlopen("libnativewindow.so", RTLD_NOW | RTLD_GLOBAL);
    if (!g_androidLib || !g_nativeWindowLib) {
        sink_log("dlopen libandroid/libnativewindow failed");
        return -1;
    }
    if (!g_fromHardwareBuffer) {
        g_fromHardwareBuffer = (void* (*)(JNIEnv*, jobject))dlsym(g_androidLib, "AHardwareBuffer_fromHardwareBuffer");
    }
    if (!g_getNativeHandle) {
        g_getNativeHandle = (const native_handle_compat* (*)(void*))dlsym(g_nativeWindowLib, "AHardwareBuffer_getNativeHandle");
        if (!g_getNativeHandle) {
            g_getNativeHandle = (const native_handle_compat* (*)(void*))dlsym(g_androidLib, "AHardwareBuffer_getNativeHandle");
        }
    }
    if (!g_fromHardwareBuffer || !g_getNativeHandle) {
        sink_log("AHardwareBuffer symbols unavailable");
        return -1;
    }
    return 0;
}

static uint32_t read_u32(const uint8_t* p) {
    uint32_t v;
    memcpy(&v, p, sizeof(v));
    return v;
}

static int send_all_msg(int fd, const void* data, size_t len, int sendFd) {
    struct msghdr msg;
    memset(&msg, 0, sizeof(msg));
    struct iovec iov;
    iov.iov_base = (void*)data;
    iov.iov_len = len;
    msg.msg_iov = &iov;
    msg.msg_iovlen = 1;
    char control[CMSG_SPACE(sizeof(int))];
    if (sendFd >= 0) {
        memset(control, 0, sizeof(control));
        msg.msg_control = control;
        msg.msg_controllen = sizeof(control);
        struct cmsghdr* cmsg = CMSG_FIRSTHDR(&msg);
        cmsg->cmsg_level = SOL_SOCKET;
        cmsg->cmsg_type = SCM_RIGHTS;
        cmsg->cmsg_len = CMSG_LEN(sizeof(int));
        memcpy(CMSG_DATA(cmsg), &sendFd, sizeof(int));
    }
    ssize_t n;
    do {
        n = sendmsg(fd, &msg, MSG_NOSIGNAL);
    } while (n < 0 && errno == EINTR);
    return n == (ssize_t)len ? 0 : -1;
}

static int accept_client(SinkContext* ctx) {
    if (ctx->clientFd >= 0) return 0;
    for (;;) {
        int fd = accept4(ctx->listenFd, NULL, NULL, SOCK_CLOEXEC | SOCK_NONBLOCK);
        if (fd >= 0) {
            ctx->clientFd = fd;
            sink_log("presenter connected");
            return 0;
        }
        if (errno == EINTR) continue;
        return -1;
    }
}

static int wait_ack(SinkContext* ctx, uint64_t seq) {
    struct timespec start;
    clock_gettime(CLOCK_MONOTONIC, &start);
    for (;;) {
        struct pollfd pfd;
        pfd.fd = ctx->clientFd;
        pfd.events = POLLIN;
        pfd.revents = 0;
        int pr = poll(&pfd, 1, 250);
        if (pr < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        if (pr == 0) {
            struct timespec now;
            clock_gettime(CLOCK_MONOTONIC, &now);
            long elapsed = (now.tv_sec - start.tv_sec) * 1000L
                    + (now.tv_nsec - start.tv_nsec) / 1000000L;
            if (elapsed > 800) return -1;
            continue;
        }
        if (pfd.revents & (POLLERR | POLLHUP | POLLNVAL)) return -1;
        DisplayAckMessage ack;
        ssize_t n = recv(ctx->clientFd, &ack, sizeof(ack), MSG_DONTWAIT);
        if (n < 0) {
            if (errno == EAGAIN || errno == EWOULDBLOCK) continue;
            if (errno == EINTR) continue;
            return -1;
        }
        if (n == 0) return -1;
        if (n == (ssize_t)sizeof(ack) && ack.magic == DISPLAY_ACK_MAGIC
                && ack.version == DISPLAY_ACK_VERSION) {
            if (ack.seq == seq) return 0;
            if (ack.seq < seq) continue;
        }
    }
}

static void drop_client(SinkContext* ctx) {
    if (ctx->clientFd >= 0) {
        close(ctx->clientFd);
        ctx->clientFd = -1;
    }
}

JNIEXPORT jlong JNICALL
Java_droidlinux_dev_DroidlinuxSink_create(JNIEnv* env, jclass cls, jstring pathObj) {
    (void)cls;
    if (!pathObj) return 0;
    const char* path = (*env)->GetStringUTFChars(env, pathObj, NULL);
    if (!path) return 0;
    size_t len = strlen(path);
    if (len >= sizeof(((struct sockaddr_un*)0)->sun_path)) {
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return 0;
    }
    int fd = socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (fd < 0) {
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return 0;
    }
    unlink(path);
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strncpy(addr.sun_path, path, sizeof(addr.sun_path) - 1);
    socklen_t addrLen = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + len + 1);
    if (bind(fd, (struct sockaddr*)&addr, addrLen) != 0) {
        sink_log("bind frame socket failed");
        close(fd);
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return 0;
    }
    chmod(path, 0666);
    if (listen(fd, 4) != 0) {
        sink_log("listen frame socket failed");
        close(fd);
        unlink(path);
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return 0;
    }
    SinkContext* ctx = (SinkContext*)calloc(1, sizeof(SinkContext));
    if (!ctx) {
        close(fd);
        unlink(path);
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return 0;
    }
    ctx->listenFd = fd;
    ctx->clientFd = -1;
    strncpy(ctx->path, path, sizeof(ctx->path) - 1);
    (*env)->ReleaseStringUTFChars(env, pathObj, path);
    return (jlong)(intptr_t)ctx;
}

JNIEXPORT jint JNICALL
Java_droidlinux_dev_DroidlinuxSink_sendFrame(JNIEnv* env, jclass cls, jlong handle,
        jobject buffer, jint seqArg, jint widthArg, jint heightArg) {
    (void)cls;
    SinkContext* ctx = (SinkContext*)(intptr_t)handle;
    if (!ctx || !buffer) return 0;
    if (load_symbols() != 0) { sink_log("load_symbols failed"); return 0; }
    if (accept_client(ctx) != 0) return 0;

    void* ahb = NULL;
    /* AHardwareBuffer_fromHardwareBuffer returns an AHardwareBuffer* whose
     * first field is the native_handle_t*; the NDK inline helper does exactly
     * this cast, so call it through the exported symbol. */
    ahb = g_fromHardwareBuffer(env, buffer);
    if (!ahb) { sink_log("fromHardwareBuffer null"); drop_client(ctx); return 0; }
    const native_handle_compat* nh = g_getNativeHandle(ahb);
    if (!nh || nh->numFds < 1 || nh->numFds + nh->numInts < 2) {
        sink_log("bad native handle");
        drop_client(ctx);
        return 0;
    }
    int bufFd = nh->data[0];
    int metaFd = nh->numFds >= 2 ? nh->data[1] : -1;
    if (bufFd < 0) {
        sink_log("bad buf fd");
        drop_client(ctx);
        return 0;
    }
    const uint8_t* raw = (const uint8_t*)nh->data;
    uint32_t magic = read_u32(raw + CB_OFF_MAGIC);
    if (magic != CB_HANDLE_MAGIC) {
        sink_log("non-cb native handle from ImageReader");
        drop_client(ctx);
        return 0;
    }
    uint32_t cbFormat = read_u32(raw + CB_OFF_FORMAT);
    uint32_t cbStride = read_u32(raw + CB_OFF_STRIDE);
    (void)read_u32(raw + CB_OFF_DRM_FORMAT);
    uint32_t cbSize = read_u32(raw + CB_OFF_BUFFER_SIZE);

    SharedMetadataPageCompat meta;
    memset(&meta, 0, sizeof(meta));
    int haveMeta = 0;
    if (metaFd >= 0) {
        ssize_t got = pread(metaFd, &meta, sizeof(meta), 0);
        if (got == (ssize_t)sizeof(meta) && meta.magic == META_MAGIC
                && meta.version == META_VERSION && meta.width > 0 && meta.height > 0) {
            haveMeta = 1;
        }
    }
    DisplayFrameMessage msg;
    memset(&msg, 0, sizeof(msg));
    msg.magic = DISPLAY_FRAME_MAGIC;
    msg.version = DISPLAY_FRAME_VERSION;
    msg.seq = (uint64_t)(uint32_t)seqArg;
    msg.width = haveMeta ? meta.width : (uint32_t)widthArg;
    msg.height = haveMeta ? meta.height : (uint32_t)heightArg;
    msg.stride = haveMeta && meta.stride > 0 ? meta.stride : (uint32_t)cbStride;
    if (msg.stride == 0) msg.stride = msg.width * 4;
    msg.format = cbFormat;
    msg.drmFourcc = haveMeta && meta.drmFourcc != 0 ? meta.drmFourcc : 0x34324241u;
    msg.bufferId = haveMeta && meta.bufferId != 0 ? meta.bufferId : msg.seq;
    msg.drmModifier = haveMeta ? meta.drmModifier : 0;
    msg.drmOffset = haveMeta ? meta.drmOffset : 0;
    msg.size = haveMeta && meta.allocationSize > 0 ? meta.allocationSize
            : (uint64_t)msg.stride * (uint64_t)msg.height;
    if (cbSize > msg.size && cbSize < (1024u * 1024u * 1024u)) msg.size = cbSize;
    msg.flags = 0;
    if (msg.width == 0 || msg.height == 0) {
        drop_client(ctx);
        return 0;
    }
    if (send_all_msg(ctx->clientFd, &msg, sizeof(msg), bufFd) != 0) {
        sink_log("sendmsg failed");
        drop_client(ctx);
        return 0;
    }
    if (wait_ack(ctx, msg.seq) != 0) {
        sink_log("ack failed");
        drop_client(ctx);
        return 0;
    }
    return 1;
}

JNIEXPORT void JNICALL
Java_droidlinux_dev_DroidlinuxSink_destroy(JNIEnv* env, jclass cls, jlong handle) {
    (void)env;
    (void)cls;
    SinkContext* ctx = (SinkContext*)(intptr_t)handle;
    if (!ctx) return;
    drop_client(ctx);
    if (ctx->listenFd >= 0) close(ctx->listenFd);
    if (ctx->path[0]) unlink(ctx->path);
    free(ctx);
}

JNIEXPORT jint JNICALL
Java_droidlinux_dev_DroidlinuxSink_bindServer(JNIEnv* env, jclass cls, jstring pathObj) {
    (void)cls;
    if (!pathObj) return -1;
    const char* path = (*env)->GetStringUTFChars(env, pathObj, NULL);
    if (!path) return -1;
    size_t len = strlen(path);
    if (len == 0 || len >= sizeof(((struct sockaddr_un*)0)->sun_path)) {
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return -1;
    }
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0) {
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return -1;
    }
    unlink(path);
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strncpy(addr.sun_path, path, sizeof(addr.sun_path) - 1);
    socklen_t addrLen = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + len + 1);
    if (bind(fd, (struct sockaddr*)&addr, addrLen) != 0) {
        sink_log("bind controller socket failed");
        close(fd);
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return -1;
    }
    chmod(path, 0666);
    if (listen(fd, 4) != 0) {
        sink_log("listen controller socket failed");
        close(fd);
        unlink(path);
        (*env)->ReleaseStringUTFChars(env, pathObj, path);
        return -1;
    }
    (*env)->ReleaseStringUTFChars(env, pathObj, path);
    return (jint)fd;
}

JNIEXPORT void JNICALL
Java_droidlinux_dev_DroidlinuxSink_chmod(JNIEnv* env, jclass cls, jstring pathObj, jint mode) {
    (void)cls;
    if (!pathObj) return;
    const char* path = (*env)->GetStringUTFChars(env, pathObj, NULL);
    if (!path) return;
    chmod(path, (mode_t)mode);
    (*env)->ReleaseStringUTFChars(env, pathObj, path);
}
