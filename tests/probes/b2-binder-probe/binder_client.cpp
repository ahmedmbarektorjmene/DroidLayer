// Genuine AOSP libbinder probe client for B2/B3. Exercises service manager
// discovery/list, Binder transactions, FD passing, caller UID/PID attribution,
// authorization denial for app UIDs, concurrency and death notifications.
#include <android/os/IServiceManager.h>
#include <binder/Binder.h>
#include <binder/IPCThreadState.h>
#include <binder/IServiceManager.h>
#include <binder/Parcel.h>
#include <binder/ProcessState.h>
#include <binder/Status.h>
#include <sys/mman.h>
#include <unistd.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "binder_probe.h"

using namespace android;

namespace {

bool waitForServiceManager() {
    for (int i = 0; i < 100; ++i) {
        sp<IBinder> ctx = ProcessState::self()->getContextObject(nullptr);
        if (ctx != nullptr && ctx->pingBinder() == NO_ERROR) return true;
        usleep(50 * 1000);
    }
    return false;
}

sp<IBinder> waitForService(const char* name, int attempts = 80) {
    for (int i = 0; i < attempts; ++i) {
        sp<IBinder> b = defaultServiceManager()->checkService(String16(name));
        if (b != nullptr) return b;
        usleep(50 * 1000);
    }
    return nullptr;
}

bool check(bool cond, const char* what) {
    fprintf(stderr, "[client] %s: %s\n", cond ? "PASS" : "FAIL", what);
    return cond;
}

class DeathRecipientImpl : public IBinder::DeathRecipient {
public:
    void binderDied(const wp<IBinder>& who) override {
        (void)who;
        auto now = std::chrono::steady_clock::now();
        int64_t ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                         now - mStart)
                         .count();
        {
            std::lock_guard<std::mutex> lock(mLock);
            mDied = true;
            mElapsedMs = ms;
        }
        fprintf(stderr, "[client] DEATH_NOTIFIED elapsed_ms=%lld\n",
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

private:
    std::mutex mLock;
    std::condition_variable mCv;
    bool mDied = false;
    int64_t mElapsedMs = 0;
    std::chrono::steady_clock::time_point mStart;
};

}  // namespace

int main(int argc, char** argv) {
    setvbuf(stderr, nullptr, _IONBF, 0);
    const std::string mode = argc > 1 ? argv[1] : "client";
    const int expectFail = 0;

    if (!waitForServiceManager()) {
        fprintf(stderr, "[client] FAIL service manager not ready\n");
        return 2;
    }
    sp<IBinder> ctx = ProcessState::self()->getContextObject(nullptr);
    sp<os::IServiceManager> sm = os::IServiceManager::asInterface(ctx);
    if (sm == nullptr) {
        fprintf(stderr, "[client] FAIL asInterface\n");
        return 2;
    }
    ProcessState::self()->startThreadPool();

    const int myUid = static_cast<int>(getuid());
    const int myPid = static_cast<int>(getpid());
    fprintf(stderr, "[client] mode=%s uid=%d pid=%d\n", mode.c_str(), myUid, myPid);
    bool allOk = true;

    if (mode == "app-auth") {
        // App-profile client: addService and listServices must be denied by
        // the service manager UID policy, while find (checkService) works.
        std::vector<std::string> list;
        binder::Status listSt = sm->listServices(
            os::IServiceManager::DUMP_FLAG_PRIORITY_ALL, &list);
        fprintf(stderr,
                "[client] app listServices ok=%d ex=%d msg=%s count=%zu\n",
                listSt.isOk() ? 1 : 0, listSt.exceptionCode(),
                listSt.exceptionMessage().c_str(), list.size());
        allOk &= check(!listSt.isOk() &&
                           listSt.exceptionCode() == binder::Status::EX_SECURITY,
                       "app listServices denied with EX_SECURITY");

        sp<BBinder> fake = sp<BBinder>::make();
        binder::Status addSt = sm->addService(
            "andlink.test.AppForged", fake, false,
            os::IServiceManager::DUMP_FLAG_PRIORITY_DEFAULT);
        fprintf(stderr,
                "[client] app addService ok=%d ex=%d msg=%s\n",
                addSt.isOk() ? 1 : 0, addSt.exceptionCode(),
                addSt.exceptionMessage().c_str());
        allOk &= check(!addSt.isOk() &&
                           addSt.exceptionCode() == binder::Status::EX_SECURITY,
                       "app addService denied with EX_SECURITY");

        sp<IBinder> echo = waitForService(andlink_probe::kEchoService);
        allOk &= check(echo != nullptr, "app checkService(find) allowed");
        if (echo != nullptr) {
            Parcel data, reply;
            data.writeInterfaceToken(String16(andlink_probe::kDescriptor));
            status_t rc = echo->transact(andlink_probe::kTxnPing, data, &reply, 0);
            allOk &= check(rc == NO_ERROR && reply.readInt32() == 42,
                           "app transaction to service allowed");
        }
        sp<IBinder> rejected =
            waitForService("andlink.test.AppForged", 2);
        allOk &= check(rejected == nullptr, "forged app service not registered");
        fprintf(stderr, "[client] APP_AUTH=%s\n", allOk ? "PASS" : "FAIL");
        return allOk ? 0 : 1;
    }

    if (mode == "death") {
        sp<IBinder> die = waitForService(andlink_probe::kDieService, 120);
        if (die == nullptr) {
            fprintf(stderr, "[client] FAIL die service not found\n");
            return 1;
        }
        sp<DeathRecipientImpl> recipient = sp<DeathRecipientImpl>::make();
        recipient->start();
        status_t link = die->linkToDeath(recipient, 0);
        allOk &= check(link == NO_ERROR, "linkToDeath");
        int64_t elapsed = 0;
        bool died = recipient->wait(5000, &elapsed);
        allOk &= check(died, "death notification received");
        fprintf(stderr, "[client] DEATH=%s elapsed_ms=%lld\n",
                allOk ? "PASS" : "FAIL", static_cast<long long>(elapsed));
        return allOk ? 0 : 1;
    }

    if (mode == "concurrency") {
        sp<IBinder> echo = waitForService(andlink_probe::kEchoService, 120);
        if (echo == nullptr) {
            fprintf(stderr, "[client] FAIL concurrency: echo service not found\n");
            return 1;
        }
        constexpr int kThreads = 8;
        constexpr int kIterations = 25;
        std::atomic<int> okCount{0};
        std::atomic<int> failCount{0};
        auto worker = [&](int tid) {
            for (int i = 0; i < kIterations; ++i) {
                // Alternate direct transaction and service-manager lookup to
                // exercise both the service and the service manager under
                // concurrent multi-threaded Binder traffic.
                if ((tid + i) % 2 == 0) {
                    Parcel data, reply;
                    data.writeInterfaceToken(String16(andlink_probe::kDescriptor));
                    status_t rc = echo->transact(andlink_probe::kTxnPing, data,
                                                 &reply, 0);
                    int32_t value = rc == NO_ERROR ? reply.readInt32() : -1;
                    int32_t seenUid = rc == NO_ERROR ? reply.readInt32() : -1;
                    int32_t seenPid = rc == NO_ERROR ? reply.readInt32() : -1;
                    if (rc == NO_ERROR && value == 42 && seenUid == myUid &&
                        seenPid == myPid) {
                        okCount.fetch_add(1);
                    } else {
                        failCount.fetch_add(1);
                    }
                } else {
                    sp<IBinder> found =
                        defaultServiceManager()->checkService(String16(andlink_probe::kEchoService));
                    if (found != nullptr && found->pingBinder() == NO_ERROR) {
                        okCount.fetch_add(1);
                    } else {
                        failCount.fetch_add(1);
                    }
                }
            }
        };
        std::vector<std::thread> threads;
        threads.reserve(kThreads);
        for (int t = 0; t < kThreads; ++t) {
            threads.emplace_back(worker, t);
        }
        for (auto& t : threads) t.join();
        const int total = kThreads * kIterations;
        fprintf(stderr,
                "[client] CONCURRENCY total=%d ok=%d fail=%d threads=%d\n",
                total, okCount.load(), failCount.load(), kThreads);
        allOk &= check(failCount.load() == 0 && okCount.load() == total,
                       "concurrent transactions and lookups");
        fprintf(stderr, "[client] CONCURRENCY_RESULT=%s\n",
                allOk ? "PASS" : "FAIL");
        return allOk ? 0 : 1;
    }

    // Generic system-client checks (system UIDs 0 and 1000).
    bool isSystemAllowed = (myUid == 0 || myUid == 1000);
    sp<IBinder> echo = waitForService(andlink_probe::kEchoService, 120);
    allOk &= check(echo != nullptr, "found echo service");
    if (echo == nullptr) {
        fprintf(stderr, "[client] CLIENT=%s\n", "FAIL");
        return 1;
    }
    {
        std::vector<std::string> list;
        binder::Status st = sm->listServices(
            os::IServiceManager::DUMP_FLAG_PRIORITY_ALL, &list);
        bool hasManager = false;
        bool hasEcho = false;
        for (const auto& n : list) {
            if (n == "manager") hasManager = true;
            if (n == andlink_probe::kEchoService) hasEcho = true;
        }
        fprintf(stderr,
                "[client] listServices ok=%d ex=%d count=%zu manager=%d echo=%d\n",
                st.isOk() ? 1 : 0, st.exceptionCode(), list.size(),
                hasManager ? 1 : 0, hasEcho ? 1 : 0);
        if (isSystemAllowed) {
            allOk &= check(st.isOk() && hasManager && hasEcho,
                           "system listServices includes manager and echo");
        } else {
            allOk &= check(!st.isOk() &&
                               st.exceptionCode() == binder::Status::EX_SECURITY,
                           "app listServices denied with EX_SECURITY");
        }
    }

    // PING with caller attribution.
    {
        Parcel data, reply;
        data.writeInterfaceToken(String16(andlink_probe::kDescriptor));
        status_t rc = echo->transact(andlink_probe::kTxnPing, data, &reply, 0);
        int32_t value = rc == NO_ERROR ? reply.readInt32() : -1;
        int32_t seenUid = rc == NO_ERROR ? reply.readInt32() : -1;
        int32_t seenPid = rc == NO_ERROR ? reply.readInt32() : -1;
        fprintf(stderr,
                "[client] PING rc=%d value=%d seen_uid=%d seen_pid=%d expected_uid=%d expected_pid=%d\n",
                rc, value, seenUid, seenPid, myUid, myPid);
        allOk &= check(rc == NO_ERROR && value == 42 &&
                           seenUid == myUid && seenPid == myPid,
                       "PING reply and UID/PID attribution");
    }

    // String transaction.
    {
        Parcel data, reply;
        data.writeInterfaceToken(String16(andlink_probe::kDescriptor));
        data.writeString16(String16("hello-binder"));
        status_t rc =
            echo->transact(andlink_probe::kTxnEchoString, data, &reply, 0);
        String16 out;
        int32_t seenUid = -1;
        if (rc == NO_ERROR) {
            reply.readString16(&out);
            seenUid = reply.readInt32();
        }
        String8 out8(out);
        fprintf(stderr, "[client] ECHO rc=%d reply=%s seen_uid=%d\n", rc,
                out8.c_str(), seenUid);
        allOk &= check(rc == NO_ERROR &&
                           std::string(out8.c_str()) == "echo:hello-binder" &&
                           seenUid == myUid,
                       "ECHO_STRING and caller UID");
    }

    // FD passing transaction.
    {
        int fd = memfd_create("andlink-fd-echo", 0);
        std::string payload =
            std::string("fd-payload-uid-") + std::to_string(myUid);
        bool fdOk = fd >= 0;
        if (fdOk) {
            fdOk = write(fd, payload.data(), payload.size()) ==
                   static_cast<ssize_t>(payload.size());
            lseek(fd, 0, SEEK_SET);
        }
        Parcel data, reply;
        data.writeInterfaceToken(String16(andlink_probe::kDescriptor));
        status_t wrc = fdOk ? data.writeFileDescriptor(fd) : BAD_VALUE;
        status_t rc = (wrc == NO_ERROR)
                          ? echo->transact(andlink_probe::kTxnFdEcho, data,
                                           &reply, 0)
                          : wrc;
        // Parcel keeps a reference to the descriptor until transact() sends
        // it; close only after the transaction completes.
        if (fd >= 0) close(fd);
        String16 out;
        int32_t seenUid = -1;
        if (rc == NO_ERROR) {
            reply.readString16(&out);
            seenUid = reply.readInt32();
        }
        String8 out8(out);
        std::string expected = "fd:" + payload + "-uid-" + std::to_string(myUid);
        fprintf(stderr, "[client] FD_ECHO rc=%d reply=%s seen_uid=%d\n", rc,
                out8.c_str(), seenUid);
        allOk &= check(rc == NO_ERROR && std::string(out8.c_str()) == expected &&
                           seenUid == myUid,
                       "FD passing and caller UID");
    }

    // WHO transaction returns both caller and server identity.
    {
        Parcel data, reply;
        data.writeInterfaceToken(String16(andlink_probe::kDescriptor));
        status_t rc = echo->transact(andlink_probe::kTxnWho, data, &reply, 0);
        int32_t callerUid = -1, callerPid = -1, selfUid = -1, selfPid = -1;
        if (rc == NO_ERROR) {
            callerUid = reply.readInt32();
            callerPid = reply.readInt32();
            selfUid = reply.readInt32();
            selfPid = reply.readInt32();
        }
        fprintf(stderr,
                "[client] WHO rc=%d caller_uid=%d caller_pid=%d server_uid=%d server_pid=%d\n",
                rc, callerUid, callerPid, selfUid, selfPid);
        allOk &= check(rc == NO_ERROR && callerUid == myUid &&
                           callerPid == myPid && selfUid == 1000,
                       "WHO caller/server identity (service uid 1000)");
    }

    fprintf(stderr, "[client] CLIENT=%s\n", allOk ? "PASS" : "FAIL");
    return allOk ? 0 : 1;
}
