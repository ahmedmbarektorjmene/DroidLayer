// Host-backed graphics composer3 service implementing
// android.hardware.graphics.composer3.IComposer/default AIDL V5.
//
// This is a real composer HAL: it tracks display/layer state, validates layer
// composition against CLIENT composition, returns command results/fences, emits
// hotplug and vsync callbacks, and supports virtual displays. It does not
// emulate SurfaceFlinger or DisplayManager state.
#include <aidl/android/hardware/common/NativeHandle.h>
#include <aidl/android/hardware/drm/HdcpLevels.h>
#include <aidl/android/hardware/graphics/common/Dataspace.h>
#include <aidl/android/hardware/graphics/common/DisplayDecorationSupport.h>
#include <aidl/android/hardware/graphics/common/DisplayHotplugEvent.h>
#include <aidl/android/hardware/graphics/common/Hdr.h>
#include <aidl/android/hardware/graphics/common/HdrConversionCapability.h>
#include <aidl/android/hardware/graphics/common/HdrConversionStrategy.h>
#include <aidl/android/hardware/graphics/common/PixelFormat.h>
#include <aidl/android/hardware/graphics/common/Transform.h>
#include <aidl/android/hardware/graphics/composer3/BnComposer.h>
#include <aidl/android/hardware/graphics/composer3/BnComposerClient.h>
#include <aidl/android/hardware/graphics/composer3/Capability.h>
#include <aidl/android/hardware/graphics/composer3/ChangedCompositionLayer.h>
#include <aidl/android/hardware/graphics/composer3/ChangedCompositionTypes.h>
#include <aidl/android/hardware/graphics/composer3/ClientTargetPropertyWithBrightness.h>
#include <aidl/android/hardware/graphics/composer3/ColorMode.h>
#include <aidl/android/hardware/graphics/composer3/CommandError.h>
#include <aidl/android/hardware/graphics/composer3/CommandResultPayload.h>
#include <aidl/android/hardware/graphics/composer3/Composition.h>
#include <aidl/android/hardware/graphics/composer3/ContentType.h>
#include <aidl/android/hardware/graphics/composer3/DimmingStage.h>
#include <aidl/android/hardware/graphics/composer3/DisplayAttribute.h>
#include <aidl/android/hardware/graphics/composer3/DisplayCapability.h>
#include <aidl/android/hardware/graphics/composer3/DisplayCommand.h>
#include <aidl/android/hardware/graphics/composer3/DisplayConfiguration.h>
#include <aidl/android/hardware/graphics/composer3/DisplayConnectionType.h>
#include <aidl/android/hardware/graphics/composer3/DisplayContentSample.h>
#include <aidl/android/hardware/graphics/composer3/DisplayContentSamplingAttributes.h>
#include <aidl/android/hardware/graphics/composer3/DisplayIdentification.h>
#include <aidl/android/hardware/graphics/composer3/DisplayRequest.h>
#include <aidl/android/hardware/graphics/composer3/FormatColorComponent.h>
#include <aidl/android/hardware/graphics/composer3/HdrCapabilities.h>
#include <aidl/android/hardware/graphics/composer3/IComposer.h>
#include <aidl/android/hardware/graphics/composer3/IComposerCallback.h>
#include <aidl/android/hardware/graphics/composer3/IComposerClient.h>
#include <aidl/android/hardware/graphics/composer3/LayerCommand.h>
#include <aidl/android/hardware/graphics/composer3/Luts.h>
#include <aidl/android/hardware/graphics/composer3/OutputType.h>
#include <aidl/android/hardware/graphics/composer3/OverlayProperties.h>
#include <aidl/android/hardware/graphics/composer3/PerFrameMetadataKey.h>
#include <aidl/android/hardware/graphics/composer3/PowerMode.h>
#include <aidl/android/hardware/graphics/composer3/PresentFence.h>
#include <aidl/android/hardware/graphics/composer3/PresentOrValidate.h>
#include <aidl/android/hardware/graphics/composer3/ReadbackBufferAttributes.h>
#include <aidl/android/hardware/graphics/composer3/RefreshRateChangedDebugData.h>
#include <aidl/android/hardware/graphics/composer3/ReleaseFences.h>
#include <aidl/android/hardware/graphics/composer3/RenderIntent.h>
#include <aidl/android/hardware/graphics/composer3/VirtualDisplay.h>
#include <aidl/android/hardware/graphics/composer3/VsyncPeriodChangeConstraints.h>
#include <aidl/android/hardware/graphics/composer3/VsyncPeriodChangeTimeline.h>
#include <aidl/android/hardware/graphics/composer3/VsyncSample.h>
#include <android/binder_auto_utils.h>
#include <android/binder_interface_utils.h>
#include <android/binder_manager.h>
#include <android/binder_process.h>
#include <android/binder_status.h>

#include "common.h"

#include <cerrno>
#include <chrono>
#include <cstring>
#include <fcntl.h>
#include <poll.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <sys/stat.h>
#include <condition_variable>
#include <atomic>
#include <cstdint>
#include <drm/drm.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <unistd.h>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <string>
#include <thread>
#include <vector>

namespace {

static bool traceEnabled() {
    static const bool enabled = std::getenv("DROIDLAYER_GRAPHICS_TRACE") != nullptr;
    return enabled;
}

#define HAL_TRACE(...)                                    \
    do {                                                  \
        if (traceEnabled()) {                             \
            fprintf(stderr, "composer: " __VA_ARGS__);    \
            fputc('\n', stderr);                         \
            fflush(stderr);                               \
        }                                                 \
    } while (0)

using droidlayer::graphics::DisplayFrameMessage;
using droidlayer::graphics::SharedMetadataPage;
namespace composer3 = aidl::android::hardware::graphics::composer3;
namespace common = aidl::android::hardware::graphics::common;

using composer3::BnComposer;
using composer3::BnComposerClient;
using composer3::Capability;
using composer3::ChangedCompositionLayer;
using composer3::ChangedCompositionTypes;
using composer3::ClientTargetPropertyWithBrightness;
using composer3::ColorMode;
using composer3::CommandError;
using composer3::CommandResultPayload;
using composer3::Composition;
using composer3::ContentType;
using composer3::DimmingStage;
using composer3::DisplayAttribute;
using composer3::DisplayCapability;
using composer3::DisplayCommand;
using composer3::DisplayConfiguration;
using composer3::DisplayConnectionType;
using composer3::DisplayContentSample;
using composer3::DisplayContentSamplingAttributes;
using composer3::DisplayIdentification;
using composer3::DisplayRequest;
using composer3::FormatColorComponent;
using composer3::HdrCapabilities;
using composer3::IComposerCallback;
using composer3::IComposerClient;
using composer3::LayerCommand;
using composer3::Luts;
using composer3::OutputType;
using composer3::OverlayProperties;
using composer3::PerFrameMetadataKey;
using composer3::PowerMode;
using composer3::PresentFence;
using composer3::PresentOrValidate;
using composer3::ReadbackBufferAttributes;
using composer3::RefreshRateChangedDebugData;
using composer3::ReleaseFences;
using composer3::RenderIntent;
using composer3::VirtualDisplay;
using composer3::VsyncPeriodChangeConstraints;
using composer3::VsyncPeriodChangeTimeline;
using composer3::VsyncSample;
using common::Dataspace;
using common::DisplayHotplugEvent;
using common::Hdr;
using common::HdrConversionCapability;
using common::HdrConversionStrategy;
using common::PixelFormat;
using common::Transform;

constexpr const char* kServiceName =
        "android.hardware.graphics.composer3.IComposer/default";
constexpr int64_t kPrimaryDisplayId = 1;
constexpr int32_t kPrimaryWidth = 1280;
constexpr int32_t kPrimaryHeight = 720;
// Desktop presentation is not tied to a physical panel refresh. Drive the
// Android scheduler at an effectively open rate so apps render as fast as the
// GPU allows instead of being capped to 60 Hz (or to the host monitor). Keep
// this in sync with OPEN_REFRESH_RATE in DroidLayerWindowManager.java.
constexpr float kOpenRefreshRateHz = 1000.0f;
constexpr int32_t kVsyncPeriodNs =
        static_cast<int32_t>(1000000000.0f / kOpenRefreshRateHz);  // open refresh
constexpr float kDefaultDpi = 160.0f;
constexpr int32_t kMaxVirtualDisplayCount = 32;
constexpr int64_t kFirstVirtualDisplayId = 2;
constexpr int64_t kMaxLayersPerDisplay = 4096;
constexpr int32_t kMaxDimension = 16384;

std::string displayFramePath() {
    const char* env = getenv("DROIDLAYER_DISPLAY_FRAME");
    return (env && *env) ? std::string(env) : std::string("/data/.droidlayer-display/frame.bin");
}

std::string displayControlPath() {
    const char* env = getenv("DROIDLAYER_DISPLAY_CONTROL");
    if (env && *env) return std::string(env);
    const std::string frame = displayFramePath();
    const size_t slash = frame.find_last_of('/');
    if (slash == std::string::npos) return "display.cfg";
    return frame.substr(0, slash + 1) + "display.cfg";
}

std::string displaySocketPath() {
    const char* env = getenv("DROIDLAYER_DISPLAY_SOCKET");
    if (env && *env) return std::string(env);
    const std::string frame = displayFramePath();
    const size_t slash = frame.find_last_of('/');
    if (slash == std::string::npos) return "display.sock";
    return frame.substr(0, slash + 1) + "display.sock";
}

// Reads the host presenter's requested primary display geometry. The host
// presenter writes this file atomically whenever the Wayland window settles at
// a new size; the composer HAL reports the geometry through the display
// configuration and hotplug reconnect path so SurfaceFlinger recreates the
// primary display at the window size.
bool readDisplayControl(const std::string& path, int32_t* outWidth, int32_t* outHeight,
                        float* outDpi) {
    FILE* file = fopen(path.c_str(), "re");
    if (!file) return false;
    char buffer[512];
    const size_t count = fread(buffer, 1, sizeof(buffer) - 1, file);
    fclose(file);
    buffer[count] = '\0';
    int32_t width = 0;
    int32_t height = 0;
    float dpi = kDefaultDpi;
    bool hasWidth = false;
    bool hasHeight = false;
    bool hasDpi = false;
    char* cursor = buffer;
    while (*cursor) {
        char* line = cursor;
        while (*cursor && *cursor != '\n') cursor++;
        if (*cursor) *cursor++ = '\0';
        char* eq = strchr(line, '=');
        if (!eq) continue;
        *eq = '\0';
        char* key = line;
        while (*key == ' ' || *key == '\t') key++;
        char* keyEnd = key + strlen(key);
        while (keyEnd > key &&
               (keyEnd[-1] == ' ' || keyEnd[-1] == '\t' || keyEnd[-1] == '\r')) {
            *--keyEnd = '\0';
        }
        const char* value = eq + 1;
        while (*value == ' ' || *value == '\t') value++;
        if (strcmp(key, "width") == 0) {
            const long v = strtol(value, nullptr, 10);
            if (v > 0 && v <= kMaxDimension) {
                width = static_cast<int32_t>(v);
                hasWidth = true;
            }
        } else if (strcmp(key, "height") == 0) {
            const long v = strtol(value, nullptr, 10);
            if (v > 0 && v <= kMaxDimension) {
                height = static_cast<int32_t>(v);
                hasHeight = true;
            }
        } else if (strcmp(key, "dpi") == 0) {
            const float v = strtof(value, nullptr);
            if (v >= 72.0f && v <= 1000.0f) {
                dpi = v;
                hasDpi = true;
            }
        }
    }
    if (!hasWidth || !hasHeight || !hasDpi) return false;
    *outWidth = width;
    *outHeight = height;
    *outDpi = dpi;
    return true;
}

struct LayerBufferInfo {
    bool valid = false;
    uint64_t bufferId = 0;
    int32_t width = 0;
    int32_t height = 0;
    uint32_t format = 0;
    uint32_t stride = 0;
    uint64_t nonzeroPixels = 0;
    uint32_t sample = 0;
};

struct LayerState {
    int64_t id = 0;
    int32_t bufferSlotCount = 0;
    Composition requestedComposition = Composition::CLIENT;
    LayerBufferInfo buffer;
};

struct CbInfo {
    uint32_t hostHandle = 0;
    uint32_t format = 0;
    uint32_t drmFormat = 0;
    uint32_t stride = 0;
    uint32_t bufferSize = 0;
    uint64_t mmapedOffset = 0;
    uint64_t usage = 0;
};

bool parseCbHandleAidl(const ::aidl::android::hardware::common::NativeHandle& handle,
                       CbInfo* out) {
    using namespace droidlayer::graphics;
    if (!out) return false;
    if (handle.fds.size() < static_cast<size_t>(kCbNumFds) ||
        handle.ints.size() < static_cast<size_t>(kCbNumInts)) {
        return false;
    }
    uint8_t data[kCbDataBytes] = {};
    std::memcpy(data + kCbNumFds * sizeof(int32_t), handle.ints.data(),
                kCbNumInts * sizeof(int32_t));
    if (readCbU32(data, kCbOffMagic) != kCbHandleMagic) return false;
    out->hostHandle = readCbU32(data, kCbOffHostHandle);
    out->format = readCbU32(data, kCbOffFormat);
    out->drmFormat = readCbU32(data, kCbOffDrmFormat);
    out->stride = readCbU32(data, kCbOffStride);
    out->bufferSize = readCbU32(data, kCbOffBufferSize);
    out->mmapedOffset = readCbU64(data, kCbOffMmapedOffset);
    out->usage = readCbU64(data, kCbOffUsage);
    return out->stride > 0 && out->bufferSize > 0;
}

bool readMetadataHeader(int fd, SharedMetadataPage* out) {
    using namespace droidlayer::graphics;
    if (fd < 0 || !out) return false;
    void* mapped = mmap(nullptr, kMetadataPageSize, PROT_READ, MAP_SHARED, fd, 0);
    if (mapped == MAP_FAILED) return false;
    std::memcpy(out, mapped, sizeof(*out));
    munmap(mapped, kMetadataPageSize);
    return out->magic == kMetadataPageMagic && out->version == kMetadataPageVersion &&
           out->width > 0 && out->height > 0 && out->stride > 0;
}

static LayerBufferInfo inspectBufferHandle(
        const ::aidl::android::hardware::common::NativeHandle& handle) {
    using namespace droidlayer::graphics;
    LayerBufferInfo info;
    CbInfo cb;
    if (!parseCbHandleAidl(handle, &cb)) return info;
    SharedMetadataPage meta{};
    if (!readMetadataHeader(handle.fds[1].get(), &meta)) return info;
    info.width = static_cast<int32_t>(meta.width);
    info.height = static_cast<int32_t>(meta.height);
    info.format = cb.format;
    info.stride = meta.stride;
    info.bufferId = meta.bufferId;
    if (info.width <= 0 || info.height <= 0 || info.width > kMaxDimension ||
        info.height > kMaxDimension ||
        info.stride < static_cast<uint32_t>(info.width) * 2 ||
        cb.bufferSize == 0 || cb.bufferSize > (1024ULL * 1024ULL * 1024ULL) ||
        cb.mmapedOffset > cb.bufferSize ||
        cb.bufferSize - cb.mmapedOffset <
            static_cast<uint64_t>(info.stride) * info.height) {
        return LayerBufferInfo{};
    }
    // Do not map or scan the buffer on the CPU: client targets are host
    // dma-buf GPU images and are presented zero-copy through the display
    // socket.
    info.valid = true;
    return info;
}

struct BufferSnapshot {
    int fd = -1;
    int metaFd = -1;
    CbInfo cb;
    SharedMetadataPage meta{};
    ~BufferSnapshot() {
        if (fd >= 0) ::close(fd);
        if (metaFd >= 0) ::close(metaFd);
    }
    BufferSnapshot() = default;
    BufferSnapshot(const BufferSnapshot&) = delete;
    BufferSnapshot& operator=(const BufferSnapshot&) = delete;
    BufferSnapshot(BufferSnapshot&& other) noexcept
        : fd(other.fd), metaFd(other.metaFd), cb(other.cb), meta(other.meta) {
        other.fd = -1;
        other.metaFd = -1;
    }
    BufferSnapshot& operator=(BufferSnapshot&& other) noexcept {
        if (this != &other) {
            if (fd >= 0) ::close(fd);
            if (metaFd >= 0) ::close(metaFd);
            fd = other.fd;
            metaFd = other.metaFd;
            other.fd = -1;
            other.metaFd = -1;
            cb = other.cb;
            meta = other.meta;
        }
        return *this;
    }
    bool valid() const {
        using namespace droidlayer::graphics;
        return fd >= 0 && metaFd >= 0 && meta.magic == kMetadataPageMagic &&
               meta.version == kMetadataPageVersion && meta.width > 0 && meta.height > 0 &&
               meta.stride > 0 && cb.bufferSize > 0;
    }
};

struct DisplayState {
    int64_t id = 0;
    bool primary = false;
    bool connected = true;
    int32_t width = kPrimaryWidth;
    int32_t height = kPrimaryHeight;
    float dpi = kDefaultDpi;
    int32_t activeConfig = 0;
    PixelFormat format = PixelFormat::RGBA_8888;
    int32_t vsyncPeriodNs = kVsyncPeriodNs;
    int32_t clientTargetSlotCount = 0;
    std::map<int32_t, BufferSnapshot> clientTargetSlots;
    int64_t nextLayerId = 1;
    std::map<int64_t, LayerState> layers;
    int64_t lastVsyncNs = 0;
    bool validated = false;
};

// Host-visible display frame published over shared memory under /data (which
// is bind-mounted from the host runtime data directory). The host Wayland
// presenter maps the same file and turns it into a native wl_surface window.
constexpr uint32_t kFrameFileMagic = 0x414c464d;  // "ALFM"
constexpr uint32_t kFrameFileVersion = 1;
constexpr uint32_t kFrameHeaderSize = 4096;
constexpr uint32_t kFrameFormatBgra8888 = 1;

class FramePublisher {
public:
    FramePublisher() {
        mCtlThread = std::thread([this] { ackThreadMain(); });
    }

    ~FramePublisher() {
        mStop.store(true);
        if (mCtlThread.joinable()) mCtlThread.join();
        for (int fd : mClients) ::close(fd);
        if (mListenFd >= 0) ::close(mListenFd);
        if (mLastFd >= 0) ::close(mLastFd);
        if (mLastFenceFd >= 0) ::close(mLastFenceFd);
        for (const auto& [seq, fd] : mPendingFences) {
            (void)seq;
            if (fd >= 0) ::close(fd);
        }
        if (!mSocketPath.empty()) ::unlink(mSocketPath.c_str());
    }

    // Takes ownership of |releaseEventFd|. Returns the published frame
    // sequence number, or 0 when no frame could be published (the eventfd is
    // closed in that case). The eventfd is signaled when the presenter
    // acknowledges that the desktop compositor released the frame or when the
    // frame is superseded before it could be presented.
    uint64_t publishRaw(int srcFd, const CbInfo& cb, const SharedMetadataPage& meta, int fenceFd,
                        int releaseEventFd, int32_t slot) {
        std::lock_guard<std::mutex> lock(mMutex);
        if (releaseEventFd < 0) return 0;
        if (srcFd < 0) {
            traceOnce("bad handle");
            ::close(releaseEventFd);
            return 0;
        }
        if (!ensureSocket()) {
            ::close(releaseEventFd);
            return 0;
        }
        acceptClientsLocked();

        using namespace droidlayer::graphics;
        const uint32_t width = meta.width;
        const uint32_t height = meta.height;
        const uint32_t stride = meta.stride;
        if (width == 0 || height == 0 || width > static_cast<uint32_t>(kMaxDimension) ||
            height > static_cast<uint32_t>(kMaxDimension) || stride < width * 2 ||
            meta.allocationSize == 0 || meta.allocationSize > (1024ULL * 1024ULL * 1024ULL) ||
            meta.drmOffset > meta.allocationSize || meta.drmFourcc == 0) {
            traceOnce("invalid target buffer metadata");
            ::close(releaseEventFd);
            return 0;
        }

        DisplayFrameMessage msg{};
        msg.magic = kDisplayFrameMagic;
        msg.version = kDisplayFrameVersion;
        msg.seq = ++mSeq;
        msg.bufferId = meta.bufferId;
        msg.width = width;
        msg.height = height;
        msg.stride = stride;
        msg.format = cb.format;
        msg.drmFourcc = meta.drmFourcc;
        msg.flags = fenceFd >= 0 ? kDisplayFrameFlagHasFence : 0;
        msg.drmModifier = meta.drmModifier;
        msg.drmOffset = meta.drmOffset;
        msg.size = meta.allocationSize;
        const uint64_t seq = msg.seq;

        if (const char* trigger = std::getenv("DROIDLAYER_DUMP_TRIGGER")) {
            std::string triggerPath(trigger);
            std::string donePath = triggerPath + ".done";
            if (::access(triggerPath.c_str(), F_OK) == 0) {
                ::rename(triggerPath.c_str(), donePath.c_str());
                std::string outPath = triggerPath + ".raw";
                pid_t pid = ::fork();
                if (pid == 0) {
                    if (srcFd != 3) {
                        ::dup2(srcFd, 3);
                    }
                    std::string wStr = std::to_string(width);
                    std::string hStr = std::to_string(height);
                    std::string fStr = std::to_string(meta.drmFourcc);
                    char modBuf[32];
                    std::snprintf(modBuf, sizeof(modBuf), "0x%016llx",
                                  (unsigned long long)meta.drmModifier);
                    std::string sStr = std::to_string(stride);
                    std::string oStr = std::to_string(meta.drmOffset);
                    ::execl("/tmp/opencode/dmabufdump", "dmabufdump", wStr.c_str(),
                            hStr.c_str(), fStr.c_str(), modBuf, sStr.c_str(), oStr.c_str(),
                            outPath.c_str(), (char*)nullptr);
                    ::_exit(127);
                } else if (pid > 0) {
                    int status = 0;
                    ::waitpid(pid, &status, 0);
                    HAL_TRACE("dumped frame to %s status=%d", outPath.c_str(), status);
                }
            }
        }

        mPendingFences[seq] = releaseEventFd;

        if (mHasLast && !mLastDelivered) {
            signalPendingLocked(mLastMsg.seq);
        }
        int dupFence = fenceFd >= 0 ? fcntl(fenceFd, F_DUPFD_CLOEXEC, 0) : -1;
        if (fenceFd >= 0 && dupFence < 0) {
            traceOnce("duplicate acquire fence failed");
            signalPendingLocked(seq);
            return 0;
        }
        bool sentAny = false;
        for (auto it = mClients.begin(); it != mClients.end();) {
            if (!sendFrame(*it, srcFd, dupFence, msg)) {
                ::close(*it);
                it = mClients.erase(it);
            } else {
                sentAny = true;
                ++it;
            }
        }
        if (mClients.empty()) {
            // No presenter received the frame; retain this newest frame for a
            // late-connecting presenter and let older frames complete.
            sentAny = false;
            signalPendingExceptLocked(seq);
        }

        if (mLastFd >= 0) ::close(mLastFd);
        if (mLastFenceFd >= 0) ::close(mLastFenceFd);
        mLastFd = fcntl(srcFd, F_DUPFD_CLOEXEC, 0);
        mLastFenceFd = dupFence >= 0 ? fcntl(dupFence, F_DUPFD_CLOEXEC, 0) : -1;
        mLastMsg = msg;
        mLastDelivered = sentAny;
        mHasLast = mLastFd >= 0;
        if (!mHasLast) {
            signalPendingLocked(seq);
        }
        if (dupFence >= 0) ::close(dupFence);

        if (mPublishCount < 25 || width != mLastLoggedWidth || height != mLastLoggedHeight) {
            HAL_TRACE("published dma-buf frame #%llu seq=%llu bufid=%llu slot=%d %ux%u fmt=%u fourcc=%08x "
                      "modifier=%016llx stride=%u size=%llu clients=%zu pending=%zu",
                      (unsigned long long)mPublishCount, (unsigned long long)seq,
                      (unsigned long long)meta.bufferId, slot, width,
                      height, msg.format, msg.drmFourcc, (unsigned long long)msg.drmModifier,
                      stride, (unsigned long long)meta.allocationSize, mClients.size(),
                      mPendingFences.size());
            mLastLoggedWidth = width;
            mLastLoggedHeight = height;
        }
        mPublishCount++;
        return seq;
    }

    // Drain presenter release acknowledgements promptly on their own thread so
    // present/release fences are not delayed until the next vsync tick.
    void ackThreadMain() {
        while (!mStop.load(std::memory_order_relaxed)) {
            std::vector<int> fds;
            {
                std::lock_guard<std::mutex> lock(mMutex);
                if (mListenFd >= 0) fds.push_back(mListenFd);
                for (int client : mClients) fds.push_back(client);
            }
            if (fds.empty()) {
                std::this_thread::sleep_for(std::chrono::milliseconds(1));
                processAcks();
                continue;
            }
            std::vector<struct pollfd> pfds;
            pfds.reserve(fds.size());
            for (int fd : fds) {
                struct pollfd pfd{};
                pfd.fd = fd;
                pfd.events = POLLIN;
                pfds.push_back(pfd);
            }
            int rc = ::poll(pfds.data(), pfds.size(), 5);
            if (rc < 0 && errno == EINTR) continue;
            processAcks();
        }
    }

    // Read presenter release acknowledgements and signal the matching display
    // fences. Safe to call from the composer vsync thread as well as from
    // command execution.
    void processAcks() {
        std::lock_guard<std::mutex> lock(mMutex);
        // Accept late-connecting presenters and deliver the retained frame even
        // if no new frame has been published yet.
        acceptClientsLocked();
        if (mClients.empty()) return;
        for (auto it = mClients.begin(); it != mClients.end();) {
            bool closed = false;
            for (;;) {
                droidlayer::graphics::DisplayAckMessage ack{};
                ssize_t n = ::recv(*it, &ack, sizeof(ack), MSG_DONTWAIT);
                if (n > 0) {
                    if (n == static_cast<ssize_t>(sizeof(ack)) &&
                        ack.magic == droidlayer::graphics::kDisplayAckMagic &&
                        ack.version == droidlayer::graphics::kDisplayAckVersion) {
                        signalPendingLocked(ack.seq);
                    }
                    continue;
                }
                if (n == 0) {
                    closed = true;
                    break;
                }
                if (errno == EINTR) continue;
                if (errno == EAGAIN || errno == EWOULDBLOCK) break;
                closed = true;
                break;
            }
            if (closed) {
                ::close(*it);
                it = mClients.erase(it);
            } else {
                ++it;
            }
        }
        if (mClients.empty()) {
            const uint64_t keep = (mHasLast && mPendingFences.count(mLastMsg.seq) != 0)
                                          ? mLastMsg.seq
                                          : 0;
            signalPendingExceptLocked(keep);
        }
    }

private:
    void signalPendingLocked(uint64_t seq) {
        auto it = mPendingFences.find(seq);
        if (it == mPendingFences.end()) return;
        int fd = it->second;
        it = mPendingFences.erase(it);
        if (fd >= 0) {
            const uint64_t one = 1;
            ssize_t written;
            do {
                written = ::write(fd, &one, sizeof(one));
            } while (written < 0 && errno == EINTR);
            ::close(fd);
        }
        if (mHasLast && mLastMsg.seq == seq) {
            mHasLast = false;
        }
    }

    void signalPendingExceptLocked(uint64_t keepSeq) {
        std::vector<uint64_t> seqs;
        seqs.reserve(mPendingFences.size());
        for (const auto& [seq, fd] : mPendingFences) {
            (void)fd;
            if (seq != keepSeq) seqs.push_back(seq);
        }
        for (uint64_t seq : seqs) {
            signalPendingLocked(seq);
        }
    }

    bool ensureSocket() {
        if (mListenFd >= 0) return true;
        const std::string path = displaySocketPath();
        const size_t slash = path.find_last_of('/');
        if (slash != std::string::npos && slash > 0) {
            const std::string dir = path.substr(0, slash);
            ::mkdir(dir.c_str(), 0775);
        }
        ::unlink(path.c_str());
        int fd = ::socket(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
        if (fd < 0) {
            traceOnce("create display socket failed");
            return false;
        }
        sockaddr_un addr{};
        addr.sun_family = AF_UNIX;
        if (path.size() >= sizeof(addr.sun_path)) {
            ::close(fd);
            traceOnce("display socket path too long");
            return false;
        }
        std::strncpy(addr.sun_path, path.c_str(), sizeof(addr.sun_path) - 1);
        if (::bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0) {
            ::close(fd);
            traceOnce("bind display socket failed");
            return false;
        }
        ::chmod(path.c_str(), 0666);
        if (::listen(fd, 8) != 0) {
            ::close(fd);
            ::unlink(path.c_str());
            traceOnce("listen display socket failed");
            return false;
        }
        mListenFd = fd;
        mSocketPath = path;
        HAL_TRACE("display socket ready at %s", path.c_str());
        return true;
    }

    void acceptClientsLocked() {
        if (mListenFd < 0) return;
        for (;;) {
            int client = ::accept4(mListenFd, nullptr, nullptr, SOCK_CLOEXEC | SOCK_NONBLOCK);
            if (client < 0) {
                if (errno == EINTR) continue;
                break;
            }
            bool sentLast = false;
            if (mHasLast && mLastFd >= 0 && mPendingFences.count(mLastMsg.seq) != 0) {
                if (!sendFrame(client, mLastFd, mLastFenceFd, mLastMsg)) {
                    ::close(client);
                    continue;
                }
                sentLast = true;
            }
            if (sentLast) mLastDelivered = true;
            mClients.push_back(client);
        }
    }

    static bool sendFrame(int client, int srcFd, int fenceFd, const DisplayFrameMessage& msg) {
        char control[CMSG_SPACE(sizeof(int) * 2)] = {};
        iovec iov{};
        iov.iov_base = const_cast<DisplayFrameMessage*>(&msg);
        iov.iov_len = sizeof(msg);
        msghdr mh{};
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        int fds[2];
        size_t fdCount = 0;
        fds[fdCount++] = srcFd;
        if ((msg.flags & droidlayer::graphics::kDisplayFrameFlagHasFence) != 0 && fenceFd >= 0) {
            fds[fdCount++] = fenceFd;
        }
        mh.msg_control = control;
        mh.msg_controllen = CMSG_SPACE(sizeof(int) * fdCount);
        cmsghdr* cmsg = CMSG_FIRSTHDR(&mh);
        cmsg->cmsg_level = SOL_SOCKET;
        cmsg->cmsg_type = SCM_RIGHTS;
        cmsg->cmsg_len = CMSG_LEN(sizeof(int) * fdCount);
        std::memcpy(CMSG_DATA(cmsg), fds, sizeof(int) * fdCount);
        for (;;) {
            ssize_t sent = ::sendmsg(client, &mh, MSG_NOSIGNAL | MSG_DONTWAIT);
            if (sent == static_cast<ssize_t>(sizeof(msg))) return true;
            if (sent < 0 && errno == EINTR) continue;
            return false;
        }
    }

    void traceOnce(const char* what) {
        if (mWarnCount++ < 4) {
            fprintf(stderr, "composer: display publisher: %s\n", what);
            fflush(stderr);
        }
    }

    std::mutex mMutex;
    std::thread mCtlThread;
    std::atomic<bool> mStop{false};
    int mListenFd = -1;
    std::string mSocketPath;
    std::vector<int> mClients;
    std::map<uint64_t, int> mPendingFences;
    int mLastFd = -1;
    int mLastFenceFd = -1;
    DisplayFrameMessage mLastMsg{};
    bool mHasLast = false;
    bool mLastDelivered = false;
    uint64_t mSeq = 0;
    uint64_t mPublishCount = 0;
    uint32_t mLastLoggedWidth = 0;
    uint32_t mLastLoggedHeight = 0;
    uint32_t mWarnCount = 0;
};

int64_t monotonicNowNs() {
    timespec ts{};
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return static_cast<int64_t>(ts.tv_sec) * 1000000000LL + ts.tv_nsec;
}

bool isValidPixelFormat(PixelFormat format) {
    switch (format) {
        case PixelFormat::RGBA_8888:
        case PixelFormat::RGBX_8888:
        case PixelFormat::RGB_888:
        case PixelFormat::RGB_565:
        case PixelFormat::BGRA_8888:
        case PixelFormat::RGBA_FP16:
        case PixelFormat::RGBA_1010102:
        case PixelFormat::BGRA_1010102:
        case PixelFormat::BGRX_1010102:
        case PixelFormat::IMPLEMENTATION_DEFINED:
            return true;
        default:
            return false;
    }
}

class ComposerClient final : public BnComposerClient {
public:
    ComposerClient() : mControlPath(displayControlPath()) {
        DisplayState primary;
        primary.id = kPrimaryDisplayId;
        primary.primary = true;
        primary.connected = true;
        mDisplays.emplace(primary.id, std::move(primary));
        mNextDisplayId = kFirstVirtualDisplayId;
        mDisplayConfigThread = std::thread([this] { displayConfigThreadMain(); });
    }

    ~ComposerClient() override {
        {
            std::lock_guard<std::mutex> lock(mVsyncMutex);
            mVsyncStop = true;
            mVsyncDisplays.clear();
        }
        mVsyncCv.notify_all();
        {
            std::lock_guard<std::mutex> lock(mDisplayConfigMutex);
            mDisplayConfigStop = true;
        }
        mDisplayConfigCv.notify_all();
        if (mVsyncThread.joinable()) mVsyncThread.join();
        if (mDisplayConfigThread.joinable()) mDisplayConfigThread.join();
    }

    ::ndk::ScopedAStatus createLayer(int64_t in_display, int32_t in_bufferSlotCount,
                                     int64_t* _aidl_return) override {
        HAL_TRACE("createLayer display=%lld slots=%d", (long long)in_display, in_bufferSlotCount);
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        if (in_bufferSlotCount <= 0) return serviceError(IComposerClient::EX_BAD_PARAMETER);
        if (display->layers.size() >= static_cast<size_t>(kMaxLayersPerDisplay)) {
            return serviceError(IComposerClient::EX_NO_RESOURCES);
        }
        LayerState layer;
        layer.id = display->nextLayerId++;
        layer.bufferSlotCount = in_bufferSlotCount;
        display->layers.emplace(layer.id, layer);
        *_aidl_return = layer.id;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus createVirtualDisplay(int32_t in_width, int32_t in_height,
                                              PixelFormat in_formatHint,
                                              int32_t in_outputBufferSlotCount,
                                              VirtualDisplay* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        if (in_width <= 0 || in_height <= 0 || in_width > kMaxDimension ||
            in_height > kMaxDimension) {
            return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        if (in_outputBufferSlotCount <= 0) {
            return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        PixelFormat format = in_formatHint;
        if (format == PixelFormat::UNSPECIFIED) format = PixelFormat::RGBA_8888;
        if (!isValidPixelFormat(format)) {
            return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        std::lock_guard<std::mutex> lock(mMutex);
        int32_t virtualCount = 0;
        for (const auto& [id, display] : mDisplays) {
            (void)id;
            if (!display.primary) virtualCount++;
        }
        if (virtualCount >= kMaxVirtualDisplayCount) {
            return serviceError(IComposerClient::EX_NO_RESOURCES);
        }
        while (mDisplays.count(mNextDisplayId) != 0) mNextDisplayId++;
        DisplayState display;
        display.id = mNextDisplayId++;
        display.primary = false;
        display.connected = true;
        display.width = in_width;
        display.height = in_height;
        display.format = format;
        display.vsyncPeriodNs = kVsyncPeriodNs;
        const int64_t id = display.id;
        mDisplays.emplace(id, std::move(display));
        _aidl_return->display = id;
        _aidl_return->format = format;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus destroyLayer(int64_t in_display, int64_t in_layer) override {
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        auto it = display->layers.find(in_layer);
        if (it == display->layers.end()) return serviceError(IComposerClient::EX_BAD_LAYER);
        display->layers.erase(it);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus destroyVirtualDisplay(int64_t in_display) override {
        std::lock_guard<std::mutex> lock(mMutex);
        auto it = mDisplays.find(in_display);
        if (it == mDisplays.end() || it->second.primary) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        mDisplays.erase(it);
        removeVsyncDisplay(in_display);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus executeCommands(
            const std::vector<DisplayCommand>& in_commands,
            std::vector<CommandResultPayload>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        _aidl_return->clear();
        std::lock_guard<std::mutex> lock(mMutex);
        mFramePublisher.processAcks();
        for (int32_t index = 0; index < static_cast<int32_t>(in_commands.size()); index++) {
            const DisplayCommand& command = in_commands[static_cast<size_t>(index)];
            DisplayState* display = findDisplayLocked(command.display);
            if (!display) {
                appendError(_aidl_return, index, IComposerClient::EX_BAD_DISPLAY);
                continue;
            }
            if (!display->connected) {
                appendError(_aidl_return, index, IComposerClient::EX_BAD_DISPLAY);
                continue;
            }
            bool layerError = false;
            bool presentResultsAppended = false;
            for (const LayerCommand& layerCommand : command.layers) {
                auto it = display->layers.find(layerCommand.layer);
                if (it == display->layers.end()) {
                    appendError(_aidl_return, index, IComposerClient::EX_BAD_LAYER);
                    layerError = true;
                    continue;
                }
                if (layerCommand.composition.has_value()) {
                    it->second.requestedComposition =
                            layerCommand.composition->composition;
                }
                if (layerCommand.buffer.has_value() &&
                    layerCommand.buffer->handle.has_value()) {
                    LayerBufferInfo info =
                            inspectBufferHandle(*layerCommand.buffer->handle);
                    if (info.valid &&
                        (!it->second.buffer.valid ||
                         info.bufferId != it->second.buffer.bufferId ||
                         info.width != it->second.buffer.width ||
                         info.height != it->second.buffer.height)) {
                        it->second.buffer = info;
                        if (mBufferTraceCount++ < 40) {
                            HAL_TRACE("layerBuffer layer=%lld id=%llu %dx%d fmt=%u stride=%u nonzero=%llu sample=%08x",
                                      (long long)layerCommand.layer,
                                      (unsigned long long)info.bufferId, info.width, info.height,
                                      info.format, info.stride,
                                      (unsigned long long)info.nonzeroPixels, info.sample);
                        }
                    }
                }
                if (layerCommand.newBufferSlotCount < 0 ||
                    layerCommand.newBufferSlotCount > 1024) {
                    appendError(_aidl_return, index, IComposerClient::EX_BAD_PARAMETER);
                    layerError = true;
                }
            }
            (void)layerError;
            if (command.activeConfig.has_value() &&
                command.activeConfig->configId != display->activeConfig) {
                appendError(_aidl_return, index, IComposerClient::EX_BAD_CONFIG);
                continue;
            }
            if (display->primary && command.clientTarget.has_value()) {
                const auto& target = *command.clientTarget;
                const int32_t slot = target.buffer.slot;
                if (target.buffer.handle.has_value()) {
                    const auto& handle = *target.buffer.handle;
                    CbInfo cb;
                    SharedMetadataPage meta{};
                    if (parseCbHandleAidl(handle, &cb) &&
                        readMetadataHeader(handle.fds[1].get(), &meta)) {
                        BufferSnapshot snap;
                        snap.fd = fcntl(handle.fds[0].get(), F_DUPFD_CLOEXEC, 0);
                        snap.metaFd = fcntl(handle.fds[1].get(), F_DUPFD_CLOEXEC, 0);
                        snap.cb = cb;
                        snap.meta = meta;
                        if (snap.valid()) {
                            display->clientTargetSlots[slot] = std::move(snap);
                            if (mClientTargetTraceCount < 20) {
                                HAL_TRACE("clientTarget handle slot=%d %ux%u fmt=%u", slot,
                                          snap.meta.width, snap.meta.height,
                                          snap.meta.drmFourcc);
                            }
                        } else if (mClientTargetTraceCount < 20) {
                            HAL_TRACE("clientTarget handle invalid slot=%d", slot);
                        }
                    } else if (mClientTargetTraceCount < 20) {
                        HAL_TRACE("clientTarget cached-only slot=%d present=%d pov=%d", slot,
                                  (int)command.presentDisplay,
                                  (int)command.presentOrValidateDisplay);
                    }
                    mClientTargetTraceCount++;
                }
            }
            if ((command.presentDisplay || command.presentOrValidateDisplay) &&
                mPresentTraceCount++ < 8) {
                size_t withBuffer = 0;
                for (const auto& [layerId, layer] : display->layers) {
                    (void)layerId;
                    if (layer.buffer.valid) withBuffer++;
                }
                HAL_TRACE("present display=%lld layers=%zu withBuffer=%zu layersInCommand=%zu",
                          (long long)command.display, display->layers.size(), withBuffer,
                          command.layers.size());
            }
            const bool validate = command.validateDisplay || command.presentOrValidateDisplay;
            if (validate) {
                std::vector<ChangedCompositionLayer> changedLayers;
                for (auto& [layerId, layer] : display->layers) {
                    if (layer.requestedComposition != Composition::CLIENT) {
                        ChangedCompositionLayer changed;
                        changed.layer = layerId;
                        changed.composition = Composition::CLIENT;
                        changedLayers.push_back(std::move(changed));
                        layer.requestedComposition = Composition::CLIENT;
                    }
                }
                if (!changedLayers.empty()) {
                    ChangedCompositionTypes changedTypes;
                    changedTypes.display = command.display;
                    changedTypes.layers = std::move(changedLayers);
                    _aidl_return->push_back(
                            CommandResultPayload::make<
                                    CommandResultPayload::Tag::changedCompositionTypes>(
                                    std::move(changedTypes)));
                    DisplayRequest displayRequest;
                    displayRequest.display = command.display;
                    displayRequest.mask = 0;
                    _aidl_return->push_back(
                            CommandResultPayload::make<
                                    CommandResultPayload::Tag::displayRequest>(
                                    std::move(displayRequest)));
                    if (command.presentOrValidateDisplay) {
                        PresentOrValidate pov;
                        pov.display = command.display;
                        pov.result = PresentOrValidate::Result::Validated;
                        _aidl_return->push_back(
                                CommandResultPayload::make<
                                        CommandResultPayload::Tag::presentOrValidateResult>(
                                        std::move(pov)));
                    }
                    display->validated = true;
                } else {
                    display->validated = true;
                    if (command.presentOrValidateDisplay) {
                        PresentOrValidate pov;
                        pov.display = command.display;
                        pov.result = PresentOrValidate::Result::Presented;
                        _aidl_return->push_back(
                                CommandResultPayload::make<
                                        CommandResultPayload::Tag::presentOrValidateResult>(
                                        std::move(pov)));
                        int frameFenceFd = publishPrimaryFrameLocked(display, command);
                        appendPresentResults(_aidl_return, *display, frameFenceFd);
                        presentResultsAppended = true;
                        display->validated = false;
                    }
                }
            }
            if (command.presentDisplay && !presentResultsAppended) {
                int frameFenceFd = publishPrimaryFrameLocked(display, command);
                appendPresentResults(_aidl_return, *display, frameFenceFd);
                display->validated = false;
            }
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getActiveConfig(int64_t in_display, int32_t* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        *_aidl_return = display->activeConfig;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getColorModes(int64_t in_display,
                                       std::vector<ColorMode>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = {ColorMode::NATIVE};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDataspaceSaturationMatrix(
            Dataspace in_dataspace, std::vector<float>* _aidl_return) override {
        (void)in_dataspace;
        if (!_aidl_return) return badParameter();
        *_aidl_return = {1.f, 0.f, 0.f, 0.f, 0.f, 1.f, 0.f, 0.f,
                         0.f, 0.f, 1.f, 0.f, 0.f, 0.f, 0.f, 1.f};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayAttribute(int64_t in_display, int32_t in_config,
                                             DisplayAttribute in_attribute,
                                             int32_t* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        if (in_config != 0) return serviceError(IComposerClient::EX_BAD_CONFIG);
        switch (in_attribute) {
            case DisplayAttribute::WIDTH:
                *_aidl_return = display->width;
                break;
            case DisplayAttribute::HEIGHT:
                *_aidl_return = display->height;
                break;
            case DisplayAttribute::VSYNC_PERIOD:
                *_aidl_return = display->vsyncPeriodNs;
                break;
            case DisplayAttribute::DPI_X:
            case DisplayAttribute::DPI_Y:
                *_aidl_return = static_cast<int32_t>(display->dpi * 1000.f);
                break;
            case DisplayAttribute::CONFIG_GROUP:
                *_aidl_return = 0;
                break;
            default:
                return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayCapabilities(
            int64_t in_display, std::vector<DisplayCapability>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        _aidl_return->clear();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayConfigs(int64_t in_display,
                                           std::vector<int32_t>* _aidl_return) override {
        HAL_TRACE("getDisplayConfigs display=%lld", (long long)in_display);
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = {0};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayConnectionType(
            int64_t in_display, DisplayConnectionType* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        *_aidl_return = display->primary ? DisplayConnectionType::INTERNAL
                                         : DisplayConnectionType::INTERNAL;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayIdentificationData(
            int64_t in_display, DisplayIdentification* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        // No EDID/port data: SurfaceFlinger falls back to legacy primary port 0.
        return serviceError(IComposerClient::EX_UNSUPPORTED);
    }

    ::ndk::ScopedAStatus getDisplayName(int64_t in_display,
                                        std::string* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        *_aidl_return = display->primary ? "droidlayer-primary-display"
                                         : "droidlayer-virtual-display-" +
                                                   std::to_string(display->id);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayVsyncPeriod(int64_t in_display,
                                               int32_t* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        *_aidl_return = display->vsyncPeriodNs;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayedContentSample(
            int64_t in_display, int64_t in_maxFrames, int64_t in_timestamp,
            DisplayContentSample* _aidl_return) override {
        (void)in_maxFrames;
        (void)in_timestamp;
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = DisplayContentSample{};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayedContentSamplingAttributes(
            int64_t in_display,
            DisplayContentSamplingAttributes* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        DisplayContentSamplingAttributes attrs;
        attrs.format = PixelFormat::RGBA_8888;
        attrs.dataspace = Dataspace::UNKNOWN;
        attrs.componentMask = static_cast<FormatColorComponent>(0);
        *_aidl_return = attrs;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayPhysicalOrientation(
            int64_t in_display, Transform* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = Transform::NONE;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getHdrCapabilities(int64_t in_display,
                                            HdrCapabilities* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        HdrCapabilities caps;
        caps.maxLuminance = 0.f;
        caps.maxAverageLuminance = 0.f;
        caps.minLuminance = 0.f;
        *_aidl_return = caps;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getMaxVirtualDisplayCount(int32_t* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        *_aidl_return = kMaxVirtualDisplayCount;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getPerFrameMetadataKeys(
            int64_t in_display, std::vector<PerFrameMetadataKey>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        _aidl_return->clear();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getReadbackBufferAttributes(
            int64_t in_display, ReadbackBufferAttributes* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return serviceError(IComposerClient::EX_UNSUPPORTED);
    }

    ::ndk::ScopedAStatus getReadbackBufferFence(
            int64_t in_display, ::ndk::ScopedFileDescriptor* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return serviceError(IComposerClient::EX_UNSUPPORTED);
    }

    ::ndk::ScopedAStatus getRenderIntents(
            int64_t in_display, ColorMode in_mode,
            std::vector<RenderIntent>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        if (in_mode != ColorMode::NATIVE) {
            return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        *_aidl_return = {RenderIntent::COLORIMETRIC};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getSupportedContentTypes(
            int64_t in_display, std::vector<ContentType>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = {ContentType::NONE, ContentType::GRAPHICS};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayDecorationSupport(
            int64_t in_display,
            std::optional<common::DisplayDecorationSupport>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        _aidl_return->reset();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus registerCallback(
            const std::shared_ptr<IComposerCallback>& in_callback) override {
        HAL_TRACE("registerCallback");
        if (!in_callback) return badParameter();
        {
            std::lock_guard<std::mutex> lock(mMutex);
            mCallback = in_callback;
        }
        // Send CONNECTED synchronously to the client, outside the state lock.
        // The primary display is always present; SurfaceFlinger then configures
        // it and creates layers.
        ::ndk::ScopedAStatus status =
                in_callback->onHotplugEvent(kPrimaryDisplayId,
                                            DisplayHotplugEvent::CONNECTED);
        if (!status.isOk()) {
            fprintf(stderr,
                    "composer: onHotplugEvent(primary CONNECTED) failed: %s\n",
                    status.getDescription().c_str());
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setActiveConfig(int64_t in_display, int32_t in_config) override {
        HAL_TRACE("setActiveConfig display=%lld config=%d", (long long)in_display, in_config);
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        if (in_config != 0) return serviceError(IComposerClient::EX_BAD_CONFIG);
        display->activeConfig = in_config;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setActiveConfigWithConstraints(
            int64_t in_display, int32_t in_config,
            const VsyncPeriodChangeConstraints& in_vsyncPeriodChangeConstraints,
            VsyncPeriodChangeTimeline* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        if (in_config != 0) return serviceError(IComposerClient::EX_BAD_CONFIG);
        display->activeConfig = in_config;
        VsyncPeriodChangeTimeline timeline;
        timeline.newVsyncAppliedTimeNanos =
                in_vsyncPeriodChangeConstraints.desiredTimeNanos > 0
                        ? in_vsyncPeriodChangeConstraints.desiredTimeNanos
                        : monotonicNowNs();
        timeline.refreshRequired = false;
        timeline.refreshTimeNanos = 0;
        *_aidl_return = timeline;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setBootDisplayConfig(int64_t in_display, int32_t in_config) override {
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        if (in_config != 0) return serviceError(IComposerClient::EX_BAD_CONFIG);
        display->activeConfig = in_config;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus clearBootDisplayConfig(int64_t in_display) override {
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getPreferredBootDisplayConfig(int64_t in_display,
                                                       int32_t* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = 0;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setAutoLowLatencyMode(int64_t in_display, bool in_on) override {
        (void)in_on;
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setClientTargetSlotCount(int64_t in_display,
                                                  int32_t in_clientTargetSlotCount) override {
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        if (in_clientTargetSlotCount < 0 || in_clientTargetSlotCount > 1024) {
            return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        display->clientTargetSlotCount = in_clientTargetSlotCount;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setColorMode(int64_t in_display, ColorMode in_mode,
                                      RenderIntent in_intent) override {
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        if (in_mode != ColorMode::NATIVE || in_intent != RenderIntent::COLORIMETRIC) {
            return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setContentType(int64_t in_display, ContentType in_type) override {
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        switch (in_type) {
            case ContentType::NONE:
            case ContentType::GRAPHICS:
            case ContentType::PHOTO:
            case ContentType::CINEMA:
            case ContentType::GAME:
                return ::ndk::ScopedAStatus::ok();
            default:
                return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
    }

    ::ndk::ScopedAStatus setDisplayedContentSamplingEnabled(
            int64_t in_display, bool in_enable, FormatColorComponent in_componentMask,
            int64_t in_maxFrames) override {
        (void)in_enable;
        (void)in_componentMask;
        (void)in_maxFrames;
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setPowerMode(int64_t in_display, PowerMode in_mode) override {
        HAL_TRACE("setPowerMode display=%lld mode=%d", (long long)in_display, (int)in_mode);
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        switch (in_mode) {
            case PowerMode::OFF:
            case PowerMode::DOZE:
            case PowerMode::ON:
            case PowerMode::DOZE_SUSPEND:
            case PowerMode::ON_SUSPEND:
                return ::ndk::ScopedAStatus::ok();
            default:
                return serviceError(IComposerClient::EX_BAD_PARAMETER);
        }
    }

    ::ndk::ScopedAStatus setReadbackBuffer(
            int64_t in_display,
            const aidl::android::hardware::common::NativeHandle& in_buffer,
            const ::ndk::ScopedFileDescriptor& in_releaseFence) override {
        (void)in_buffer;
        (void)in_releaseFence;
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return serviceError(IComposerClient::EX_UNSUPPORTED);
    }

    ::ndk::ScopedAStatus setVsyncEnabled(int64_t in_display, bool in_enabled) override {
        HAL_TRACE("setVsyncEnabled display=%lld enabled=%d", (long long)in_display, in_enabled);
        {
            std::lock_guard<std::mutex> lock(mMutex);
            if (!findDisplayLocked(in_display)) {
                return serviceError(IComposerClient::EX_BAD_DISPLAY);
            }
        }
        setVsyncDisplay(in_display, in_enabled);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setIdleTimerEnabled(int64_t in_display,
                                             int32_t in_timeoutMs) override {
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        if (in_timeoutMs < 0) return serviceError(IComposerClient::EX_BAD_PARAMETER);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getOverlaySupport(OverlayProperties* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        *_aidl_return = OverlayProperties{};
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getHdrConversionCapabilities(
            std::vector<HdrConversionCapability>* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        _aidl_return->clear();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setHdrConversionStrategy(
            const HdrConversionStrategy& in_conversionStrategy,
            Hdr* _aidl_return) override {
        (void)in_conversionStrategy;
        if (!_aidl_return) return badParameter();
        *_aidl_return = Hdr::INVALID;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus setRefreshRateChangedCallbackDebugEnabled(
            int64_t in_display, bool in_enabled) override {
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        mRefreshRateDebugEnabled = in_enabled;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getDisplayConfigurations(
            int64_t in_display, int32_t in_maxFrameIntervalNs,
            std::vector<DisplayConfiguration>* _aidl_return) override {
        HAL_TRACE("getDisplayConfigurations display=%lld", (long long)in_display);
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        _aidl_return->clear();
        if (in_maxFrameIntervalNs > 0 &&
            display->vsyncPeriodNs > in_maxFrameIntervalNs) {
            return ::ndk::ScopedAStatus::ok();
        }
        DisplayConfiguration config;
        config.configId = 0;
        config.width = display->width;
        config.height = display->height;
        config.dpi = DisplayConfiguration::Dpi{display->dpi, display->dpi};
        config.configGroup = 0;
        config.vsyncPeriod = display->vsyncPeriodNs;
        config.vrrConfig.reset();
        config.hdrOutputType = OutputType::SDR;
        _aidl_return->push_back(std::move(config));
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus notifyExpectedPresent(
            int64_t in_display,
            const composer3::ClockMonotonicTimestamp& in_expectedPresentTime,
            int32_t in_frameIntervalNs) override {
        (void)in_expectedPresentTime;
        (void)in_frameIntervalNs;
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getMaxLayerPictureProfiles(int64_t in_display,
                                                   int32_t* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        *_aidl_return = 0;
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus startHdcpNegotiation(
            int64_t in_display,
            const aidl::android::hardware::drm::HdcpLevels& in_levels) override {
        (void)in_levels;
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        return serviceError(IComposerClient::EX_UNSUPPORTED);
    }

    ::ndk::ScopedAStatus getLuts(
            int64_t in_display, const std::vector<composer3::Buffer>& in_buffers,
            std::vector<Luts>* _aidl_return) override {
        (void)in_buffers;
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        if (!findDisplayLocked(in_display)) {
            return serviceError(IComposerClient::EX_BAD_DISPLAY);
        }
        _aidl_return->clear();
        return serviceError(IComposerClient::EX_UNSUPPORTED);
    }

    ::ndk::ScopedAStatus getDisplayKnownVsyncSample(
            int64_t in_display, VsyncSample* _aidl_return) override {
        if (!_aidl_return) return badParameter();
        std::lock_guard<std::mutex> lock(mMutex);
        DisplayState* display = findDisplayLocked(in_display);
        if (!display) return serviceError(IComposerClient::EX_BAD_DISPLAY);
        VsyncSample sample;
        sample.timestampNs =
                display->lastVsyncNs != 0 ? display->lastVsyncNs : monotonicNowNs();
        sample.vsyncPeriodNs = display->vsyncPeriodNs;
        *_aidl_return = sample;
        return ::ndk::ScopedAStatus::ok();
    }

private:
    static ::ndk::ScopedAStatus badParameter() {
        return serviceError(IComposerClient::EX_BAD_PARAMETER);
    }

    static ::ndk::ScopedAStatus serviceError(int32_t code) {
        return ::ndk::ScopedAStatus::fromServiceSpecificError(code);
    }

    DisplayState* findDisplayLocked(int64_t id) {
        auto it = mDisplays.find(id);
        return it == mDisplays.end() ? nullptr : &it->second;
    }

    static void appendError(std::vector<CommandResultPayload>* out, int32_t index,
                            int32_t code) {
        CommandError error;
        error.commandIndex = index;
        error.errorCode = code;
        out->push_back(CommandResultPayload::make<CommandResultPayload::Tag::error>(
                std::move(error)));
    }

    // Android sync code requires real sync_file fences. Host kernels here
    // have no /dev/sw_sync, so export a DRM syncobj fence: a signaled binary
    // syncobj on the guest-visible render node gives an already-signaled
    // sync_file understood by sync_file_info/sync_merge. Frame release pacing
    // stays internal via the presenter acknowledgement eventfd below.
    class SyncFileFenceSource {
    public:
        static int exportSignaled() {
            static SyncFileFenceSource source;
            return source.exportOne();
        }

    private:
        SyncFileFenceSource() {
            const char* nodes[] = {"/dev/dri/renderD128", "/dev/dri/renderD129",
                                   "/dev/dri/renderD130", "/dev/dri/renderD131"};
            for (const char* node : nodes) {
                int fd = ::open(node, O_RDWR | O_CLOEXEC);
                if (fd < 0) continue;
                struct drm_syncobj_create create {};
                create.flags = DRM_SYNCOBJ_CREATE_SIGNALED;
                if (::ioctl(fd, DRM_IOCTL_SYNCOBJ_CREATE, &create) == 0 &&
                    create.handle != 0) {
                    mFd = fd;
                    mHandle = create.handle;
                    return;
                }
                ::close(fd);
            }
            HAL_TRACE("sync_file fence source: no DRM render node available");
        }

        ~SyncFileFenceSource() {
            if (mFd >= 0 && mHandle != 0) {
                struct drm_syncobj_destroy destroy {};
                destroy.handle = mHandle;
                (void)::ioctl(mFd, DRM_IOCTL_SYNCOBJ_DESTROY, &destroy);
            }
            if (mFd >= 0) ::close(mFd);
        }

        int exportOne() {
            std::lock_guard<std::mutex> lock(mMutex);
            if (mFd < 0 || mHandle == 0) return -1;
            struct drm_syncobj_handle handle {};
            handle.handle = mHandle;
            handle.flags = DRM_SYNCOBJ_HANDLE_TO_FD_FLAGS_EXPORT_SYNC_FILE;
            handle.fd = -1;
            if (::ioctl(mFd, DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD, &handle) < 0) {
                HAL_TRACE("sync_file export failed errno=%d", errno);
                return -1;
            }
            return handle.fd;
        }

        int mFd = -1;
        uint32_t mHandle = 0;
        std::mutex mMutex;
    };

    static int makeSignaledFenceFd() {
        return SyncFileFenceSource::exportSignaled();
    }

    static int makeUnsignaledFenceFd() {
        return eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    }

    static ::ndk::ScopedFileDescriptor makeSignaledFence() {
        return ::ndk::ScopedFileDescriptor(makeSignaledFenceFd());
    }

    static int dupOrSignaledFence(int sourceFd) {
        if (sourceFd >= 0) {
            int fd = fcntl(sourceFd, F_DUPFD_CLOEXEC, 0);
            if (fd >= 0) return fd;
        }
        return makeSignaledFenceFd();
    }

    // Publish the primary display client target and return a fresh owning fd
    // for this frame's release-eventfd, or -1 when no frame was published.
    int publishPrimaryFrameLocked(DisplayState* display, const DisplayCommand& command) {
        if (!display->primary || !command.clientTarget.has_value()) return -1;
        const int32_t slot = command.clientTarget->buffer.slot;
        auto it = display->clientTargetSlots.find(slot);
        if (it == display->clientTargetSlots.end() || !it->second.valid()) {
            HAL_TRACE("no cached client target for slot=%d", slot);
            return -1;
        }
        int fenceBase = makeUnsignaledFenceFd();
        if (fenceBase < 0) return -1;
        int publishFd = fcntl(fenceBase, F_DUPFD_CLOEXEC, 0);
        if (publishFd < 0) {
            close(fenceBase);
            return -1;
        }
        const int fenceFd = command.clientTarget->buffer.fence.get();
        const uint64_t seq = mFramePublisher.publishRaw(
                it->second.fd, it->second.cb, it->second.meta, fenceFd, publishFd, slot);
        close(fenceBase);
        if (seq == 0) return -1;
        // Present/release fences returned to Android are real sync_files.
        // Buffer reuse acknowledgement remains the presenter's internal eventfd.
        return -1;
    }

    // Takes ownership of |frameFenceFd| (which may be -1). All returned
    // fences share that eventfd so one presenter release acknowledgement
    // completes the display present fence and every layer release fence.
    static void appendPresentResults(std::vector<CommandResultPayload>* out,
                                     const DisplayState& display, int frameFenceFd) {
        PresentFence presentFence;
        presentFence.display = display.id;
        presentFence.fence =
                ::ndk::ScopedFileDescriptor(dupOrSignaledFence(frameFenceFd));
        out->push_back(CommandResultPayload::make<CommandResultPayload::Tag::presentFence>(
                std::move(presentFence)));
        ReleaseFences releaseFences;
        releaseFences.display = display.id;
        releaseFences.layers.reserve(display.layers.size());
        for (const auto& [layerId, layer] : display.layers) {
            (void)layer;
            ReleaseFences::Layer entry;
            entry.layer = layerId;
            entry.fence = ::ndk::ScopedFileDescriptor(dupOrSignaledFence(frameFenceFd));
            releaseFences.layers.push_back(std::move(entry));
        }
        out->push_back(CommandResultPayload::make<CommandResultPayload::Tag::releaseFences>(
                std::move(releaseFences)));
        if (frameFenceFd >= 0) close(frameFenceFd);
    }

    void setVsyncDisplay(int64_t displayId, bool enabled) {
        {
            std::lock_guard<std::mutex> lock(mVsyncMutex);
            if (enabled) {
                mVsyncDisplays.insert(displayId);
                if (!mVsyncThread.joinable()) {
                    mVsyncStop = false;
                    mVsyncThread = std::thread([this] { vsyncThreadMain(); });
                }
            } else {
                mVsyncDisplays.erase(displayId);
            }
        }
        mVsyncCv.notify_all();
    }

    void removeVsyncDisplay(int64_t displayId) {
        {
            std::lock_guard<std::mutex> lock(mVsyncMutex);
            mVsyncDisplays.erase(displayId);
        }
        mVsyncCv.notify_all();
    }

    void displayConfigThreadMain() {
        while (true) {
            {
                std::unique_lock<std::mutex> lock(mDisplayConfigMutex);
                if (mDisplayConfigCv.wait_for(lock, std::chrono::milliseconds(50),
                                             [this] { return mDisplayConfigStop; })) {
                    return;
                }
            }
            int32_t width = 0;
            int32_t height = 0;
            float dpi = 0.0f;
            if (!readDisplayControl(mControlPath, &width, &height, &dpi)) continue;
            std::shared_ptr<IComposerCallback> callback;
            bool changed = false;
            {
                std::lock_guard<std::mutex> lock(mMutex);
                DisplayState* display = findDisplayLocked(kPrimaryDisplayId);
                if (!display) continue;
                if (display->width != width || display->height != height ||
                    display->dpi != dpi) {
                    display->width = width;
                    display->height = height;
                    display->dpi = dpi;
                    changed = true;
                    callback = mCallback;
                }
            }
            if (!changed) continue;
            HAL_TRACE("primary display config %dx%d dpi=%.1f", width, height, dpi);
            if (!callback) continue;
            // Hotplug CONNECTED on an already connected primary is the AIDL
            // composer reconnect path: SurfaceFlinger reloads display modes,
            // recreates the primary DisplayDevice and notifies DisplayManager.
            auto status =
                    callback->onHotplugEvent(kPrimaryDisplayId, DisplayHotplugEvent::CONNECTED);
            if (!status.isOk()) {
                fprintf(stderr, "composer: onHotplugEvent(primary reconnect) failed: %s\n",
                        status.getDescription().c_str());
            }
        }
    }

    void vsyncThreadMain() {
        auto nextTick = std::chrono::steady_clock::now();
        while (true) {
            std::set<int64_t> displays;
            {
                std::unique_lock<std::mutex> lock(mVsyncMutex);
                mVsyncCv.wait(lock, [this] {
                    return mVsyncStop || !mVsyncDisplays.empty();
                });
                if (mVsyncStop) break;
                displays = mVsyncDisplays;
            }
            nextTick += std::chrono::nanoseconds(kVsyncPeriodNs);
            const auto nowSteady = std::chrono::steady_clock::now();
            if (nextTick < nowSteady) {
                nextTick = nowSteady + std::chrono::nanoseconds(kVsyncPeriodNs);
            }
            std::this_thread::sleep_until(nextTick);
            {
                std::unique_lock<std::mutex> lock(mVsyncMutex);
                if (mVsyncStop) break;
                displays = mVsyncDisplays;
            }
            if (displays.empty()) continue;
            const int64_t timestamp = monotonicNowNs();
            std::shared_ptr<IComposerCallback> callback;
            std::vector<std::pair<int64_t, int32_t>> targets;
            {
                std::lock_guard<std::mutex> lock(mMutex);
                callback = mCallback;
                for (int64_t id : displays) {
                    DisplayState* display = findDisplayLocked(id);
                    if (!display) continue;
                    display->lastVsyncNs = timestamp;
                    targets.emplace_back(id, display->vsyncPeriodNs);
                }
            }
            if (!callback) continue;
            if (timestamp < mVsyncRetryAfterNs) continue;
            bool failed = false;
            for (const auto& [id, periodNs] : targets) {
                auto status = callback->onVsync(id, timestamp, periodNs);
                if (!status.isOk()) {
                    failed = true;
                    if (mVsyncFailureCount < 3 || (mVsyncFailureCount % 120) == 0) {
                        fprintf(stderr, "composer: onVsync(%lld) failed: %s\n",
                                static_cast<long long>(id), status.getDescription().c_str());
                    }
                }
            }
            if (failed) {
                ++mVsyncFailureCount;
                // Back off briefly if the SurfaceFlinger callback has gone
                // away or its binder queue is full, instead of flooding the
                // binder transport at every vsync period.
                const int shift = mVsyncFailureCount > 4 ? 4 : mVsyncFailureCount - 1;
                const int64_t retryMs = 250LL << (shift > 2 ? 2 : shift);
                mVsyncRetryAfterNs = timestamp + retryMs * 1000000LL;
            } else {
                mVsyncFailureCount = 0;
                mVsyncRetryAfterNs = 0;
            }
        }
    }

    FramePublisher mFramePublisher;
    std::string mControlPath;

    std::mutex mMutex;
    std::map<int64_t, DisplayState> mDisplays;
    int64_t mNextDisplayId = kFirstVirtualDisplayId;
    std::shared_ptr<IComposerCallback> mCallback;
    bool mRefreshRateDebugEnabled = false;

    std::mutex mVsyncMutex;
    std::condition_variable mVsyncCv;
    uint64_t mPresentTraceCount = 0;
    uint64_t mClientTargetTraceCount = 0;
    int mBufferTraceCount = 0;
    std::set<int64_t> mVsyncDisplays;
    bool mVsyncStop = false;
    std::thread mVsyncThread;
    int64_t mVsyncRetryAfterNs = 0;
    int mVsyncFailureCount = 0;

    std::mutex mDisplayConfigMutex;
    std::condition_variable mDisplayConfigCv;
    bool mDisplayConfigStop = false;
    std::thread mDisplayConfigThread;
};

class ComposerService final : public BnComposer {
public:
    ::ndk::ScopedAStatus createClient(
            std::shared_ptr<IComposerClient>* _aidl_return) override {
        HAL_TRACE("createClient");
        if (!_aidl_return) {
            return ::ndk::ScopedAStatus::fromServiceSpecificError(
                    IComposerClient::EX_BAD_PARAMETER);
        }
        auto client = ndk::SharedRefBase::make<ComposerClient>();
        *_aidl_return = std::move(client);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus getCapabilities(
            std::vector<Capability>* _aidl_return) override {
        HAL_TRACE("getCapabilities");
        if (!_aidl_return) {
            return ::ndk::ScopedAStatus::fromServiceSpecificError(
                    IComposerClient::EX_BAD_PARAMETER);
        }
        *_aidl_return = {Capability::PRESENT_FENCE_IS_NOT_RELIABLE};
        return ::ndk::ScopedAStatus::ok();
    }
};

}  // namespace

int main() {
    ABinderProcess_setThreadPoolMaxThreadCount(8);
    ABinderProcess_startThreadPool();
    auto service = ndk::SharedRefBase::make<ComposerService>();
    binder_status_t status = STATUS_OK;
    for (int attempt = 0; attempt < 100; attempt++) {
        status = AServiceManager_addService(service->asBinder().get(), kServiceName);
        if (status == STATUS_OK) break;
        std::this_thread::sleep_for(std::chrono::milliseconds(100));
    }
    if (status != STATUS_OK) {
        fprintf(stderr, "composer: failed to register %s: status=%d\n",
                kServiceName, status);
        return 1;
    }
    fprintf(stderr,
            "composer: registered %s (primary display=%lld default 1280x720@%.0fHz "
            "open refresh, dynamic geometry from %s, max virtual displays=%d)\n",
            kServiceName, static_cast<long long>(kPrimaryDisplayId),
            static_cast<double>(kOpenRefreshRateHz), displayControlPath().c_str(),
            kMaxVirtualDisplayCount);
    ABinderProcess_joinThreadPool();
    return 0;
}
