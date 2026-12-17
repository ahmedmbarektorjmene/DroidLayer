// Genuine AOSP libhidlbase/libhwbinder probe for B3 hwservicemanager.
// It links generated HIDL bindings for android.hidl.manager@1.2,
// android.hidl.token@1.0 and a test-only IEcho interface, and talks to the
// real hwservicemanager process started by the production andlinkd session.
//
// Binary modes:
//   root-client | client | concurrency | death | app-auth | notify-client | late-client
//   service | die-service | late-service
#include <android/hidl/base/1.0/IBase.h>
#include <android/hidl/manager/1.0/IServiceNotification.h>
#include <android/hidl/manager/1.2/IServiceManager.h>
#include <android/hidl/token/1.0/ITokenManager.h>
#include <andlink/test/1.0/IEcho.h>
#include <hidl/HidlSupport.h>
#include <hidl/HidlTransportSupport.h>
#include <hidl/ServiceManagement.h>
#include <hidl/Status.h>
#include <hwbinder/IPCThreadState.h>
#include <hwbinder/ProcessState.h>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

using android::hardware::hidl_handle;
using android::hardware::hidl_string;
using android::hardware::hidl_vec;
using android::hardware::hidl_death_recipient;
using android::hardware::Return;
using android::hardware::Void;
using android::hardware::configureRpcThreadpool;
using android::hardware::joinRpcThreadpool;
using android::hardware::defaultServiceManager1_2;
using android::hardware::defaultServiceManager;
using android::hardware::hidl_vec;
using android::hardware::IPCThreadState;
using android::hidl::base::V1_0::IBase;
using android::hidl::manager::V1_0::IServiceNotification;
using android::hidl::manager::V1_2::IServiceManager;
using android::hidl::token::V1_0::ITokenManager;
using android::sp;
using android::wp;
using namespace android::hidl;
using namespace android::hidl::manager;

static const char* kEchoDescriptor = "andlink.test@1.0::IEcho";

static int32_t currentUid() {
    return static_cast<int32_t>(IPCThreadState::self()->getCallingUid());
}
static int32_t currentServerCallerUid() {
    return static_cast<int32_t>(IPCThreadState::self()->getCallingUid());
}

static bool check(bool cond, const char* what) {
    fprintf(stderr, "[client] %s: %s\n", cond ? "PASS" : "FAIL", what);
    return cond;
}

struct EchoImpl : public andlink::test::V1_0::IEcho {
    Return<void> echoPing(echoPing_cb cb) override {
        int32_t uid = static_cast<int32_t>(IPCThreadState::self()->getCallingUid());
        int32_t pid = static_cast<int32_t>(IPCThreadState::self()->getCallingPid());
        fprintf(stderr, "[svc] PING caller_uid=%d caller_pid=%d\n", uid, pid);
        cb(42, uid, pid);
        return Void();
    }
    Return<void> echo(const hidl_string& input, echo_cb cb) override {
        int32_t uid = static_cast<int32_t>(IPCThreadState::self()->getCallingUid());
        int32_t pid = static_cast<int32_t>(IPCThreadState::self()->getCallingPid());
        std::string reply = "echo:";
        reply += std::string(input);
        fprintf(stderr, "[svc] ECHO input=%s caller_uid=%d caller_pid=%d\n",
                std::string(input).c_str(), uid, pid);
        cb(reply, uid, pid);
        return Void();
    }
    Return<void> fdEcho(const hidl_handle& fd, fdEcho_cb cb) override {
        int32_t uid = static_cast<int32_t>(IPCThreadState::self()->getCallingUid());
        int32_t pid = static_cast<int32_t>(IPCThreadState::self()->getCallingPid());
        std::string payload;
        const native_handle_t* nh = fd.getNativeHandle();
        if (nh != nullptr && nh->numFds > 0) {
            int rfd = nh->data[0];
            char buf[128];
            ssize_t n = read(rfd, buf, sizeof(buf) - 1);
            if (n > 0) {
                buf[n] = 0;
                payload.assign(buf, static_cast<size_t>(n));
            }
        }
        std::string reply = "fd:" + payload;
        fprintf(stderr, "[svc] FDEcho reply=%s caller_uid=%d caller_pid=%d\n",
                reply.c_str(), uid, pid);
        cb(reply, uid, pid);
        return Void();
    }
};

struct NotificationImpl : public IServiceNotification {
    void prepare(const std::string& fqName, const std::string& name,
                 bool expectPreexisting) {
        mFqName = fqName;
        mName = name;
        mExpectPreexisting = expectPreexisting;
        mReceived = false;
    }
    Return<void> onRegistration(const hidl_string& fqName, const hidl_string& name,
                                bool preexisting) override {
        fprintf(stderr, "[client] NOTIFICATION fq=%s name=%s preexisting=%d\n",
                std::string(fqName).c_str(), std::string(name).c_str(),
                preexisting ? 1 : 0);
        std::lock_guard<std::mutex> lock(mLock);
        if (std::string(fqName) == mFqName && std::string(name) == mName) {
            mReceived = true;
            mPreexisting = preexisting;
            mCv.notify_all();
        }
        return Void();
    }
    bool wait(int timeoutMs, bool* preexisting) {
        std::unique_lock<std::mutex> lock(mLock);
        if (!mCv.wait_for(lock, std::chrono::milliseconds(timeoutMs),
                          [&] { return mReceived; })) {
            return false;
        }
        *preexisting = mPreexisting;
        return true;
    }
    bool matchesExpected(bool preexisting) const {
        return mReceived && preexisting == mExpectPreexisting;
    }
    std::mutex mLock;
    std::condition_variable mCv;
    bool mReceived = false;
    bool mPreexisting = false;
    bool mExpectPreexisting = true;
    std::string mFqName;
    std::string mName;
};

struct DeathImpl : public hidl_death_recipient {
    void serviceDied(uint64_t cookie, const wp<IBase>& who) override {
        (void)who;
        auto now = std::chrono::steady_clock::now();
        int64_t ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                         now - mStart)
                         .count();
        std::lock_guard<std::mutex> lock(mLock);
        mCookie = cookie;
        mDied = true;
        mElapsedMs = ms;
        fprintf(stderr, "[client] DEATH_NOTIFIED cookie=%llu elapsed_ms=%lld\n",
                static_cast<unsigned long long>(cookie),
                static_cast<long long>(ms));
        mCv.notify_all();
    }
    void start() { mStart = std::chrono::steady_clock::now(); }
    bool wait(int timeoutMs, int64_t* elapsed) {
        std::unique_lock<std::mutex> lock(mLock);
        if (!mCv.wait_for(lock, std::chrono::milliseconds(timeoutMs),
                          [&] { return mDied; })) {
            return false;
        }
        *elapsed = mElapsedMs;
        return true;
    }
    std::mutex mLock;
    std::condition_variable mCv;
    std::chrono::steady_clock::time_point mStart;
    bool mDied = false;
    uint64_t mCookie = 0;
    int64_t mElapsedMs = 0;
};

static void startClientPool() {
    configureRpcThreadpool(4, true);
    std::thread([] { joinRpcThreadpool(); }).detach();
}

static sp<IServiceManager> waitForManager() {
    for (int i = 0; i < 100; ++i) {
        sp<IServiceManager> sm = defaultServiceManager1_2();
        if (sm != nullptr) {
            return sm;
        }
        usleep(50 * 1000);
    }
    return nullptr;
}

static sp<andlink::test::V1_0::IEcho> waitForEcho(const sp<IServiceManager>& sm,
                                                  const char* name) {
    for (int i = 0; i < 100; ++i) {
        auto ret = sm->get(kEchoDescriptor, name);
        sp<IBase> base = ret.isOk() ? ret.withDefault(nullptr) : nullptr;
        if (base != nullptr) {
            auto cast = andlink::test::V1_0::IEcho::castFrom(base);
            if (cast.isOk() && cast.withDefault(nullptr) != nullptr) {
                return cast;
            }
        }
        usleep(50 * 1000);
    }
    return nullptr;
}

static int runService(const char* name, bool die) {
    sp<andlink::test::V1_0::IEcho> echo = sp<EchoImpl>::make();
    startClientPool();
    sp<IServiceManager> sm = waitForManager();
    if (sm == nullptr) {
        fprintf(stderr, "[svc] FAIL null service manager\n");
        return 1;
    }
    auto ret = sm->add(name, echo);
    bool ok = ret.isOk() && ret.withDefault(false);
    if (!ok) {
        fprintf(stderr, "[svc] FAIL add(name=%s) ex=%s\n", name,
                ret.isOk() ? "none" : ret.description().c_str());
        return 2;
    }
    fprintf(stderr, "[svc] ECHO_READY name=%s pid=%d uid=%d\n", name,
            static_cast<int>(getpid()), static_cast<int>(getuid()));
    if (die) {
        std::this_thread::sleep_for(std::chrono::seconds(3));
        fprintf(stderr, "[svc] DIE_EXITING pid=%d\n", static_cast<int>(getpid()));
        return 0;
    }
    while (true) {
        pause();
    }
    return 0;
}

static int runClient(const char* name, bool expectApp) {
    startClientPool();
    sp<IServiceManager> sm = waitForManager();
    bool allOk = true;
    allOk &= check(sm != nullptr, "defaultServiceManager1_2 non-null");
    if (sm == nullptr) return 1;

    sp<andlink::test::V1_0::IEcho> echo = waitForEcho(sm, "default");
    allOk &= check(echo != nullptr, "IEcho/default discovered via hwservicemanager");
    if (echo == nullptr && !expectApp) return 1;

    int32_t myUid = static_cast<int32_t>(getuid());
    int32_t myPid = static_cast<int32_t>(getpid());
    if (expectApp) {
        // App UIDs (not root/AID_SYSTEM) may find and transact with services,
        // but list() and add() must be denied by hwservicemanager.
        hidl_vec<hidl_string> listed;
        auto lr = sm->list([&](const hidl_vec<hidl_string>& v) { listed = v; });
        allOk &= check(lr.isOk() && listed.size() == 0,
                       "app list() returns empty under UID policy");
        sp<andlink::test::V1_0::IEcho> forged = sp<EchoImpl>::make();
        auto ar = sm->add("forged", forged);
        bool addDenied = !ar.isOk() || !ar.withDefault(false);
        allOk &= check(addDenied, "app add() denied");
        if (echo == nullptr) {
            fprintf(stderr, "[client] APP_AUTH=%s\n", allOk ? "PASS" : "FAIL");
            return allOk ? 0 : 1;
        }
        auto pr = echo->echoPing([&](int32_t value, int32_t uid, int32_t pid) {
            allOk &= check(value == 42 && uid == myUid && pid == myPid,
                           "app PING reply and UID/PID attribution");
        });
        allOk &= check(pr.isOk(), "app transaction allowed");
        auto gr = sm->get(kEchoDescriptor, "forged");
        sp<IBase> forgedBase = gr.isOk() ? gr.withDefault(nullptr) : nullptr;
        allOk &= check(gr.isOk() && forgedBase == nullptr,
                       "forged app service not registered");
        fprintf(stderr, "[client] APP_AUTH=%s\n", allOk ? "PASS" : "FAIL");
        return allOk ? 0 : 1;
    }

    // System/root client: list, manager getTransport, custom HIDL method
    // transactions, FD passing, notifications and token manager.
    hidl_vec<hidl_string> listed;
    auto lr = sm->list([&](const hidl_vec<hidl_string>& v) { listed = v; });
    bool sawManager = false, sawToken = false, sawEcho = false;
    if (lr.isOk()) {
        for (size_t i = 0; i < listed.size(); ++i) {
            std::string s = listed[i];
            if (s.find("android.hidl.manager@1.2::IServiceManager/default") !=
                std::string::npos) sawManager = true;
            if (s.find("android.hidl.token@1.0::ITokenManager/default") !=
                std::string::npos) sawToken = true;
            if (s.find("andlink.test@1.0::IEcho/default") != std::string::npos)
                sawEcho = true;
        }
    }
    allOk &= check(lr.isOk() && sawManager && sawToken && sawEcho,
                   "manager list includes manager, token and IEcho");

    auto transport = sm->getTransport("android.hidl.manager@1.2::IServiceManager",
                                      "default");
    allOk &= check(transport.isOk() &&
                       transport.withDefault(IServiceManager::Transport::EMPTY) ==
                           IServiceManager::Transport::HWBINDER,
                   "getTransport(IServiceManager) is HWBINDER from VINTF");

    auto pr = echo->echoPing([&](int32_t value, int32_t uid, int32_t pid) {
        fprintf(stderr, "[client] PING rc value=%d seen_uid=%d seen_pid=%d expected_uid=%d expected_pid=%d\n",
                value, uid, pid, myUid, myPid);
        allOk &= check(value == 42 && uid == myUid && pid == myPid,
                       "HIDL PING reply and UID/PID attribution");
    });
    allOk &= check(pr.isOk(), "HIDL ping transaction ok");

    auto er = echo->echo("hello-hidl", [&](const hidl_string& reply, int32_t uid,
                                           int32_t) {
        std::string r = reply;
        allOk &= check(r == "echo:hello-hidl" && uid == myUid,
                       "HIDL echo reply and caller UID");
        fprintf(stderr, "[client] ECHO reply=%s seen_uid=%d\n", r.c_str(), uid);
    });
    allOk &= check(er.isOk(), "HIDL echo transaction ok");

    int mfd = memfd_create("hidl-fd", MFD_CLOEXEC);
    if (mfd >= 0) {
        const char* payload = "fd-hidl-payload";
        ssize_t wr = write(mfd, payload, strlen(payload));
        (void)wr;
        lseek(mfd, 0, SEEK_SET);
    }
    native_handle_t* nh = native_handle_create(1, 0);
    if (mfd >= 0 && nh != nullptr) {
        nh->data[0] = mfd;
        hidl_handle handle(nh);
        auto fr = echo->fdEcho(handle, [&](const hidl_string& reply, int32_t uid,
                                           int32_t pid) {
            std::string r = reply;
            allOk &= check(r == "fd:fd-hidl-payload" && uid == myUid && pid == myPid,
                           "HIDL FD passing and caller UID/PID");
            fprintf(stderr, "[client] FDEcho reply=%s seen_uid=%d seen_pid=%d\n",
                    r.c_str(), uid, pid);
        });
        allOk &= check(fr.isOk(), "HIDL fdEcho transaction ok");
        native_handle_delete(nh);
    } else {
        allOk &= check(false, "HIDL FD setup");
    }
    if (mfd >= 0) close(mfd);

    sp<NotificationImpl> notif = sp<NotificationImpl>::make();
    notif->prepare(kEchoDescriptor, "default", true);
    auto nr = sm->registerForNotifications(kEchoDescriptor, "default", notif);
    bool nreg = nr.isOk() && nr.withDefault(false);
    bool preexisting = false;
    bool notified = nreg && notif->wait(3000, &preexisting);
    allOk &= check(notified && preexisting,
                   "HIDL preexisting service notification delivered");
    if (nreg) {
        auto ur = sm->unregisterForNotifications(kEchoDescriptor, "default", notif);
        allOk &= check(ur.isOk() && ur.withDefault(false),
                       "HIDL unregisterForNotifications succeeds");
    }

    auto tr = sm->get("android.hidl.token@1.0::ITokenManager", "default");
    sp<IBase> tokenBase = tr.isOk() ? tr.withDefault(nullptr) : nullptr;
    sp<ITokenManager> tm = nullptr;
    if (tokenBase != nullptr) {
        auto cast = ITokenManager::castFrom(tokenBase);
        if (cast.isOk()) tm = cast;
    }
    allOk &= check(tm != nullptr, "ITokenManager/default resolved via hwservicemanager");
    if (tm != nullptr) {
        hidl_vec<uint8_t> token;
        auto cr = tm->createToken(echo, [&](const hidl_vec<uint8_t>& t) { token = t; });
        bool tokenOk = cr.isOk() && token.size() > 0;
        allOk &= check(tokenOk, "ITokenManager createToken returns token");
        if (tokenOk) {
            auto gr = tm->get(token);
            sp<IBase> fetched = gr.isOk() ? gr.withDefault(nullptr) : nullptr;
            allOk &= check(fetched != nullptr,
                           "ITokenManager get(token) returns interface");
            auto ur = tm->unregister(token);
            allOk &= check(ur.isOk() && ur.withDefault(false),
                           "ITokenManager unregister(token) succeeds");
        }
    }
    fprintf(stderr, "[client] CLIENT=%s\n", allOk ? "PASS" : "FAIL");
    return allOk ? 0 : 1;
}

static int runConcurrency() {
    startClientPool();
    sp<IServiceManager> sm = waitForManager();
    bool allOk = check(sm != nullptr, "concurrency manager");
    if (sm == nullptr) return 1;
    sp<andlink::test::V1_0::IEcho> echo = waitForEcho(sm, "default");
    allOk &= check(echo != nullptr, "concurrency echo service");
    if (echo == nullptr) return 1;
    constexpr int kThreads = 8;
    constexpr int kIterations = 25;
    std::atomic<int> okCount{0};
    std::atomic<int> failCount{0};
    const int32_t myUid = static_cast<int32_t>(getuid());
    const int32_t myPid = static_cast<int32_t>(getpid());
    auto worker = [&](int tid) {
        for (int i = 0; i < kIterations; ++i) {
            if ((tid + i) % 2 == 0) {
                bool ok = false;
                auto ret = echo->echoPing([&](int32_t value, int32_t uid, int32_t pid) {
                    ok = (value == 42 && uid == myUid && pid == myPid);
                });
                if (ret.isOk() && ok) {
                    okCount.fetch_add(1);
                } else {
                    failCount.fetch_add(1);
                }
            } else {
                auto ret = sm->get(kEchoDescriptor, "default");
                sp<IBase> base = ret.isOk() ? ret.withDefault(nullptr) : nullptr;
                if (base != nullptr) {
                    okCount.fetch_add(1);
                } else {
                    failCount.fetch_add(1);
                }
            }
        }
    };
    std::vector<std::thread> threads;
    threads.reserve(kThreads);
    for (int t = 0; t < kThreads; ++t) threads.emplace_back(worker, t);
    for (auto& t : threads) t.join();
    const int total = kThreads * kIterations;
    fprintf(stderr,
            "[client] CONCURRENCY total=%d ok=%d fail=%d threads=%d\n", total,
            okCount.load(), failCount.load(), kThreads);
    allOk &= check(failCount.load() == 0 && okCount.load() == total,
                   "concurrent HIDL transactions and manager lookups");
    fprintf(stderr, "[client] CONCURRENCY_RESULT=%s\n",
            allOk ? "PASS" : "FAIL");
    return allOk ? 0 : 1;
}

static int runDeath() {
    startClientPool();
    sp<IServiceManager> sm = waitForManager();
    bool allOk = check(sm != nullptr, "death manager");
    if (sm == nullptr) return 1;
    sp<andlink::test::V1_0::IEcho> die = waitForEcho(sm, "die");
    allOk &= check(die != nullptr, "die service discovered");
    if (die == nullptr) return 1;
    sp<DeathImpl> recipient = sp<DeathImpl>::make();
    recipient->start();
    auto lr = die->linkToDeath(recipient, 7);
    allOk &= check(lr.isOk() && lr.withDefault(false), "HIDL linkToDeath");
    int64_t elapsed = 0;
    bool died = recipient->wait(5000, &elapsed);
    allOk &= check(died, "HIDL death notification received");
    fprintf(stderr, "[client] DEATH=%s elapsed_ms=%lld\n",
            allOk ? "PASS" : "FAIL", static_cast<long long>(elapsed));
    return allOk ? 0 : 1;
}

static int runLateClient() {
    startClientPool();
    sp<IServiceManager> sm = waitForManager();
    bool allOk = check(sm != nullptr, "late manager");
    if (sm == nullptr) return 1;
    sp<NotificationImpl> notif = sp<NotificationImpl>::make();
    notif->prepare(kEchoDescriptor, "late", false);
    auto nr = sm->registerForNotifications(kEchoDescriptor, "late", notif);
    allOk &= check(nr.isOk() && nr.withDefault(false),
                   "HIDL registerForNotifications for later registration");
    bool preexisting = true;
    bool notified = nr.isOk() && notif->wait(8000, &preexisting);
    allOk &= check(notified && !preexisting,
                   "HIDL new service notification delivered (preexisting=false)");
    if (notified) {
        auto ur = sm->unregisterForNotifications(kEchoDescriptor, "late", notif);
        allOk &= check(ur.isOk() && ur.withDefault(false),
                       "HIDL unregister late notification");
    }
    fprintf(stderr, "[client] LATE_NOTIFY=%s\n", allOk ? "PASS" : "FAIL");
    return allOk ? 0 : 1;
}

static int runAppDeviceDenial() {
    int fd = open("/dev/hwbinder", O_RDWR | O_CLOEXEC);
    bool denied = (fd < 0);
    if (fd >= 0) close(fd);
    bool ok = check(denied, "app profile cannot open /dev/hwbinder");
    fprintf(stderr, "[client] DEVICE_DENIAL=%s\n", ok ? "PASS" : "FAIL");
    return ok ? 0 : 1;
}

int main(int argc, char** argv) {
    setvbuf(stderr, nullptr, _IONBF, 0);
    const std::string mode = argc > 1 ? argv[1] : "client";
    if (mode == "app-device") return runAppDeviceDenial();
    if (mode == "service") return runService("default", false);
    if (mode == "die-service") return runService("die", true);
    if (mode == "late-service") {
        std::this_thread::sleep_for(std::chrono::seconds(2));
        return runService("late", false);
    }
    if (mode == "root-client") return runClient("root", false);
    if (mode == "client") return runClient("client", false);
    if (mode == "app-auth") return runClient("app", true);
    if (mode == "concurrency") return runConcurrency();
    if (mode == "death") return runDeath();
    if (mode == "notify-client") return runClient("notify", false);
    if (mode == "late-client") return runLateClient();
    fprintf(stderr, "unknown mode: %s\n", mode.c_str());
    return 64;
}
