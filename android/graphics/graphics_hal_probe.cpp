// Probe exercising the host-backed allocator, mapper and composer3 HALs over
// real Binder services, with real memfd pixel reads/writes and composer state.
#include <aidl/android/hardware/common/NativeHandle.h>
#include <aidl/android/hardware/graphics/allocator/AllocationResult.h>
#include <aidl/android/hardware/graphics/allocator/BufferDescriptorInfo.h>
#include <aidl/android/hardware/graphics/allocator/IAllocator.h>
#include <aidl/android/hardware/graphics/common/DisplayHotplugEvent.h>
#include <aidl/android/hardware/graphics/common/PixelFormat.h>
#include <aidl/android/hardware/graphics/composer3/BnComposerCallback.h>
#include <aidl/android/hardware/graphics/composer3/CommandResultPayload.h>
#include <aidl/android/hardware/graphics/composer3/DisplayCommand.h>
#include <aidl/android/hardware/graphics/composer3/DisplayConfiguration.h>
#include <aidl/android/hardware/graphics/composer3/IComposer.h>
#include <aidl/android/hardware/graphics/composer3/IComposerClient.h>
#include <aidl/android/hardware/graphics/composer3/ParcelableComposition.h>
#include <android/binder_manager.h>
#include <android/binder_process.h>
#include <android/hardware/graphics/mapper/IMapper.h>
#include <cutils/native_handle.h>
#include "native_handle_aidl.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstring>
#include <dlfcn.h>
#include <thread>
#include <vector>

using namespace aidl::android::hardware::graphics;
using aidl::android::hardware::common::NativeHandle;
using aidl::android::hardware::graphics::allocator::AllocationResult;
using aidl::android::hardware::graphics::allocator::BufferDescriptorInfo;
using aidl::android::hardware::graphics::allocator::IAllocator;
using aidl::android::hardware::graphics::common::DisplayHotplugEvent;
using aidl::android::hardware::graphics::common::HdrConversionCapability;
using aidl::android::hardware::graphics::common::PixelFormat;
using namespace aidl::android::hardware::graphics::composer3;

namespace {
int gFailures = 0;
void check(bool ok, const char* what) {
    if (ok) {
        printf("PASS: %s\n", what);
    } else {
        printf("FAIL: %s\n", what);
        gFailures++;
    }
}

class ProbeCallback final : public BnComposerCallback {
public:
    std::atomic<int> hotplug{0};
    std::atomic<int> vsync{0};
    ::ndk::ScopedAStatus onHotplug(int64_t in_display, bool in_connected) override {
        (void)in_display;
        if (in_connected) hotplug++;
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus onRefresh(int64_t) override { return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus onSeamlessPossible(int64_t) override { return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus onVsync(int64_t, int64_t, int32_t) override {
        vsync++;
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus onVsyncPeriodTimingChanged(
            int64_t, const VsyncPeriodChangeTimeline&) override {
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus onVsyncIdle(int64_t) override { return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus onRefreshRateChangedDebug(const RefreshRateChangedDebugData&) override {
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus onHotplugEvent(int64_t in_display,
                                        DisplayHotplugEvent in_event) override {
        (void)in_display;
        if (in_event == DisplayHotplugEvent::CONNECTED) hotplug++;
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus onHdcpLevelsChanged(
            int64_t, const aidl::android::hardware::drm::HdcpLevels&) override {
        return ::ndk::ScopedAStatus::ok();
    }
};

std::shared_ptr<IAllocator> connectAllocator() {
    ndk::SpAIBinder binder(AServiceManager_waitForService(
            "android.hardware.graphics.allocator.IAllocator/default"));
    if (!binder.get()) return nullptr;
    return IAllocator::fromBinder(binder);
}

bool testAllocatorAndMapper() {
    auto allocator = connectAllocator();
    check(allocator != nullptr, "allocator service connected");
    if (!allocator) return false;
    BufferDescriptorInfo desc;
    const char* name = "graphics_hal_probe";
    std::memcpy(desc.name.data(), name, std::strlen(name));
    desc.width = 64;
    desc.height = 32;
    desc.layerCount = 1;
    desc.format = PixelFormat::RGBA_8888;
    desc.usage = static_cast<aidl::android::hardware::graphics::common::BufferUsage>(
            static_cast<int64_t>(
                    aidl::android::hardware::graphics::common::BufferUsage::CPU_WRITE_OFTEN) |
            static_cast<int64_t>(
                    aidl::android::hardware::graphics::common::BufferUsage::CPU_READ_OFTEN) |
            static_cast<int64_t>(
                    aidl::android::hardware::graphics::common::BufferUsage::GPU_TEXTURE));
    AllocationResult result;
    auto status = allocator->allocate2(desc, 1, &result);
    check(status.isOk(), "allocator.allocate2 ok");
    check(result.buffers.size() == 1, "allocator returned one buffer");
    if (!status.isOk() || result.buffers.size() != 1) return false;
    const NativeHandle& aidlHandle = result.buffers[0];
    bool hasData = !aidlHandle.fds.empty() && !aidlHandle.ints.empty();
    check(hasData, "allocator handle has fd+metadata ints");

    void* lib = dlopen("/vendor/lib64/hw/mapper.droidlayer.so", RTLD_NOW | RTLD_LOCAL);
    check(lib != nullptr, "mapper.droidlayer.so dlopen");
    if (!lib) return false;
    auto load = reinterpret_cast<AIMapper_Error (*)(AIMapper**)>(
            dlsym(lib, "AIMapper_loadIMapper"));
    check(load != nullptr, "AIMapper_loadIMapper symbol");
    if (!load) return false;
    AIMapper* mapper = nullptr;
    check(load(&mapper) == AIMAPPER_ERROR_NONE && mapper && mapper->version == AIMAPPER_VERSION_5,
          "mapper V5 loaded");
    if (!mapper) return false;

    native_handle_t* raw = droidlayer::graphics::dupFromAidl(aidlHandle);
    check(raw != nullptr, "aidl handle converted to native_handle_t");
    if (!raw) return false;
    buffer_handle_t imported = nullptr;
    auto err = mapper->v5.importBuffer(raw, &imported);
    check(err == AIMAPPER_ERROR_NONE && imported != nullptr, "mapper importBuffer");
    if (err != AIMAPPER_ERROR_NONE || !imported) {
        native_handle_close(raw);
        native_handle_delete(raw);
        return false;
    }
    uint32_t numFds = 0, numInts = 0;
    check(mapper->v5.getTransportSize(imported, &numFds, &numInts) == AIMAPPER_ERROR_NONE &&
                  numFds == 1 && numInts == 28,
          "mapper getTransportSize (1 fd, 28 ints)");

    ARect region{0, 0, 0, 0};
    void* data = nullptr;
    const uint64_t lockUsage = static_cast<uint64_t>(
            aidl::android::hardware::graphics::common::BufferUsage::CPU_WRITE_OFTEN) |
            static_cast<uint64_t>(aidl::android::hardware::graphics::common::BufferUsage::CPU_READ_OFTEN);
    err = mapper->v5.lock(imported, lockUsage, region, -1, &data);
    check(err == AIMAPPER_ERROR_NONE && data != nullptr, "mapper lock");
    if (err == AIMAPPER_ERROR_NONE && data) {
        auto* pixels = static_cast<uint8_t*>(data);
        const int widthBytes = 64 * 4;
        for (int y = 0; y < 32; y++) {
            for (int x = 0; x < widthBytes; x++) {
                pixels[y * widthBytes + x] = static_cast<uint8_t>((x + y * 7) & 0xff);
            }
        }
        check(pixels[0] == 0 && pixels[1] == 1 && pixels[widthBytes] == 7,
              "mapper pixel write visible");
    }
    int releaseFence = -2;
    check(mapper->v5.unlock(imported, &releaseFence) == AIMAPPER_ERROR_NONE && releaseFence == -1,
          "mapper unlock (-1 fence)");

    // Import a second handle to the same memfd and verify the written pattern
    // is visible through the shared mapping.
    buffer_handle_t imported2 = nullptr;
    err = mapper->v5.importBuffer(raw, &imported2);
    check(err == AIMAPPER_ERROR_NONE && imported2 != nullptr, "mapper second importBuffer");
    if (err == AIMAPPER_ERROR_NONE && imported2) {
        void* data2 = nullptr;
        err = mapper->v5.lock(imported2, lockUsage, region, -1, &data2);
        bool ok = err == AIMAPPER_ERROR_NONE && data2 != nullptr;
        if (ok) {
            auto* p2 = static_cast<uint8_t*>(data2);
            check(p2[0] == 0 && p2[1] == 1 && p2[2] == 2 && p2[64 * 4] == 7,
                  "mapper cross-import pixel persistence");
        } else {
            check(false, "mapper second lock");
        }
        int rf2 = -1;
        mapper->v5.unlock(imported2, &rf2);
        mapper->v5.freeBuffer(imported2);
    }
    check(mapper->v5.freeBuffer(imported) == AIMAPPER_ERROR_NONE, "mapper freeBuffer imported");
    native_handle_close(raw);
    native_handle_delete(raw);
    return true;
}

bool testComposer() {
    ndk::SpAIBinder binder(AServiceManager_waitForService(
            "android.hardware.graphics.composer3.IComposer/default"));
    check(binder.get() != nullptr, "composer service connected");
    if (!binder.get()) return false;
    auto composer = IComposer::fromBinder(binder);
    check(composer != nullptr, "IComposer proxy");
    if (!composer) return false;
    std::vector<Capability> caps;
    check(composer->getCapabilities(&caps).isOk() &&
                  std::find(caps.begin(), caps.end(),
                            Capability::PRESENT_FENCE_IS_NOT_RELIABLE) != caps.end(),
          "composer getCapabilities includes PRESENT_FENCE_IS_NOT_RELIABLE");
    std::shared_ptr<IComposerClient> client;
    check(composer->createClient(&client).isOk() && client != nullptr,
          "composer createClient");
    if (!client) return false;
    auto callback = ndk::SharedRefBase::make<ProbeCallback>();
    auto reg = client->registerCallback(callback);
    check(reg.isOk(), "composer registerCallback ok");
    check(callback->hotplug.load() >= 1, "composer hotplug CONNECTED delivered");

    std::vector<DisplayConfiguration> configs;
    check(client->getDisplayConfigurations(1, 100000000, &configs).isOk() &&
                  configs.size() == 1 && configs[0].width == 1280 &&
                  configs[0].height == 720 && configs[0].vsyncPeriod == 1000000,
          "composer getDisplayConfigurations 1280x720@1000Hz open refresh");
    int32_t maxVirtual = 0;
    check(client->getMaxVirtualDisplayCount(&maxVirtual).isOk() && maxVirtual == 4,
          "composer getMaxVirtualDisplayCount=4");

    int64_t layer = 0;
    check(client->createLayer(1, 64, &layer).isOk() && layer > 0,
          "composer createLayer primary");
    if (layer <= 0) return false;
    {
        std::vector<DisplayCommand> emptyBatch;
        std::vector<CommandResultPayload> emptyResults;
        auto emptyStatus = client->executeCommands(emptyBatch, &emptyResults);
        check(emptyStatus.isOk(), "composer executeCommands empty batch");
    }
    {
        // Parcel roundtrip guards AIDL layout/ABI agreement with the payload.
        DisplayCommand dc;
        dc.display = 1;
        dc.validateDisplay = true;
        ndk::ScopedAParcel parcel(AParcel_create());
        binder_status_t ws = dc.writeToParcel(parcel.get());
        AParcel_setDataPosition(parcel.get(), 0);
        DisplayCommand dc2;
        binder_status_t rs = dc2.readFromParcel(parcel.get());
        std::vector<DisplayCommand> vecIn;
        vecIn.push_back(std::move(dc2));
        ndk::ScopedAParcel vecParcel(AParcel_create());
        binder_status_t vw = ::ndk::AParcel_writeData(vecParcel.get(), vecIn);
        AParcel_setDataPosition(vecParcel.get(), 0);
        std::vector<DisplayCommand> vecOut;
        binder_status_t vr = ::ndk::AParcel_readData(vecParcel.get(), &vecOut);
        check(ws == STATUS_OK && rs == STATUS_OK && dc2.display == 1 &&
                      dc2.validateDisplay && vw == STATUS_OK && vr == STATUS_OK &&
                      vecOut.size() == 1 && vecOut[0].display == 1 &&
                      vecOut[0].validateDisplay,
              "DisplayCommand vector parcel roundtrip");
    }
    {
        ClockMonotonicTimestamp ts;
        ts.timestampNanos = 123456;
        check(client->notifyExpectedPresent(1, ts, 1000000).isOk(),
              "composer notifyExpectedPresent");
    }
    DisplayCommand validate;
    validate.display = 1;
    validate.validateDisplay = true;
    validate.layers.emplace_back();
    validate.layers.back().layer = layer;
    validate.layers.back().composition = ParcelableComposition{Composition::DEVICE};
    std::vector<CommandResultPayload> results;
    std::vector<DisplayCommand> batch;
    batch.push_back(std::move(validate));
    auto st = client->executeCommands(batch, &results);
    bool sawChanged = false, sawRequest = false;
    for (const auto& r : results) {
        if (r.getTag() == CommandResultPayload::Tag::changedCompositionTypes) {
            const auto& c = r.get<CommandResultPayload::Tag::changedCompositionTypes>();
            if (c.display == 1 && c.layers.size() == 1 && c.layers[0].layer == layer &&
                c.layers[0].composition == Composition::CLIENT) {
                sawChanged = true;
            }
        }
        if (r.getTag() == CommandResultPayload::Tag::displayRequest) sawRequest = true;
    }
    check(st.isOk() && sawChanged && sawRequest,
          "composer validateDisplay reports DEVICE->CLIENT (+displayRequest)");
    DisplayCommand accept;
    accept.display = 1;
    accept.acceptDisplayChanges = true;
    results.clear();
    batch.clear();
    batch.push_back(std::move(accept));
    auto acceptStatus = client->executeCommands(batch, &results);
    check(acceptStatus.isOk(),
          "composer acceptDisplayChanges ok");
    DisplayCommand present;
    present.display = 1;
    present.presentDisplay = true;
    results.clear();
    batch.clear();
    batch.push_back(std::move(present));
    st = client->executeCommands(batch, &results);
    bool sawPresent = false, sawRelease = false;
    for (const auto& r : results) {
        if (r.getTag() == CommandResultPayload::Tag::presentFence) sawPresent = true;
        if (r.getTag() == CommandResultPayload::Tag::releaseFences) {
            const auto& rel = r.get<CommandResultPayload::Tag::releaseFences>();
            if (rel.display == 1 && rel.layers.size() == 1 && rel.layers[0].layer == layer)
                sawRelease = true;
        }
    }
    check(st.isOk() && sawPresent && sawRelease,
          "composer presentDisplay returns present+release fences");
    DisplayCommand pov;
    pov.display = 1;
    pov.presentOrValidateDisplay = true;
    results.clear();
    batch.clear();
    batch.push_back(std::move(pov));
    st = client->executeCommands(batch, &results);
    bool sawPresented = false;
    for (const auto& r : results) {
        if (r.getTag() == CommandResultPayload::Tag::presentOrValidateResult) {
            const auto& v = r.get<CommandResultPayload::Tag::presentOrValidateResult>();
            if (v.result == PresentOrValidate::Result::Presented) sawPresented = true;
        }
    }
    check(st.isOk() && sawPresented,
          "composer presentOrValidateDisplay Presented when unchanged");

    check(client->setVsyncEnabled(1, true).isOk(), "composer setVsyncEnabled(true)");
    for (int i = 0; i < 30 && callback->vsync.load() == 0; i++) {
        std::this_thread::sleep_for(std::chrono::milliseconds(10));
    }
    check(callback->vsync.load() >= 1, "composer onVsync callback delivered");
    check(client->setVsyncEnabled(1, false).isOk(), "composer setVsyncEnabled(false)");

    VirtualDisplay vd;
    auto vst = client->createVirtualDisplay(320, 240, PixelFormat::RGBA_8888, 1, &vd);
    check(vst.isOk() && vd.display >= 2 && vd.format == PixelFormat::RGBA_8888,
          "composer createVirtualDisplay");
    if (vst.isOk()) {
        std::vector<DisplayConfiguration> vconfigs;
        check(client->getDisplayConfigurations(vd.display, 100000000, &vconfigs).isOk() &&
                      vconfigs.size() == 1 && vconfigs[0].width == 320 &&
                      vconfigs[0].height == 240,
              "composer virtual display config 320x240");
        int64_t vlayer = 0;
        check(client->createLayer(vd.display, 4, &vlayer).isOk() && vlayer > 0,
              "composer virtual display createLayer");
        check(client->destroyLayer(vd.display, vlayer).isOk(),
              "composer virtual display destroyLayer");
        check(client->destroyVirtualDisplay(vd.display).isOk(),
              "composer destroyVirtualDisplay");
    }
    check(client->destroyLayer(1, layer).isOk(), "composer destroyLayer primary");
    return true;
}
}  // namespace

int main() {
    ABinderProcess_setThreadPoolMaxThreadCount(4);
    ABinderProcess_startThreadPool();
    printf("graphics_hal_probe: start\n");
    if (!testAllocatorAndMapper()) gFailures++;
    if (!testComposer()) gFailures++;
    printf("graphics_hal_probe: %s (failures=%d)\n", gFailures == 0 ? "PASS" : "FAIL", gFailures);
    return gFailures == 0 ? 0 : 1;
}
