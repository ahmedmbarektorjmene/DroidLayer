// Genuine AOSP libbinder test service used by the B2/B3 probe.
// Registers with the genuine servicemanager through the production session
// supervisor and serves Binder transactions from system/app UID clients.
#include <android/os/IServiceManager.h>
#include <binder/Binder.h>
#include <binder/IPCThreadState.h>
#include <binder/Parcel.h>
#include <binder/ProcessState.h>
#include <binder/Status.h>
#include <unistd.h>

#include <chrono>
#include <cstdio>
#include <cstring>
#include <string>
#include <thread>

#include "binder_probe.h"

using namespace android;

namespace {

void waitForServiceManager() {
    IPCThreadState* ipc = IPCThreadState::self();
    for (int i = 0; i < 100; ++i) {
        sp<IBinder> ctx = ProcessState::self()->getContextObject(nullptr);
        if (ctx != nullptr && ctx->pingBinder() == NO_ERROR) {
            (void)ipc;
            return;
        }
        usleep(50 * 1000);
    }
    fprintf(stderr, "[svc] service manager did not become ready\n");
    _exit(2);
}

std::string readFdContents(int fd) {
    std::string out;
    char buf[256];
    for (;;) {
        ssize_t n = read(fd, buf, sizeof(buf));
        if (n > 0) {
            out.append(buf, static_cast<size_t>(n));
        } else if (n == 0) {
            break;
        } else if (errno == EINTR) {
            continue;
        } else {
            break;
        }
    }
    return out;
}

class ProbeBinder : public BBinder {
public:
    ProbeBinder(std::string name) : mName(std::move(name)) {}
    const String16& getInterfaceDescriptor() const override {
        static const String16 kDesc{String16(andlink_probe::kDescriptor)};
        return kDesc;
    }
    status_t onTransact(uint32_t code, const Parcel& data, Parcel* reply,
                        uint32_t flags) override {
        if (code == IBinder::PING_TRANSACTION) {
            return BBinder::onTransact(code, data, reply, flags);
        }
        uid_t callingUid = IPCThreadState::self()->getCallingUid();
        pid_t callingPid = IPCThreadState::self()->getCallingPid();
        const bool tokenOk = data.checkInterface(this);
        fprintf(stderr,
                "[svc:%s] txn=%u self_uid=%d calling_uid=%d calling_pid=%d token_ok=%d\n",
                mName.c_str(), code, static_cast<int>(getuid()),
                static_cast<int>(callingUid), static_cast<int>(callingPid),
                tokenOk ? 1 : 0);
        if (!tokenOk) {
            return BAD_TYPE;
        }
        switch (code) {
            case andlink_probe::kTxnPing: {
                reply->writeInt32(42);
                reply->writeInt32(static_cast<int32_t>(callingUid));
                reply->writeInt32(static_cast<int32_t>(callingPid));
                return NO_ERROR;
            }
            case andlink_probe::kTxnEchoString: {
                String16 in;
                if (data.readString16(&in) != NO_ERROR) return BAD_VALUE;
                String8 in8(in);
                std::string out = std::string("echo:") + in8.c_str();
                reply->writeString16(String16(out.c_str()));
                reply->writeInt32(static_cast<int32_t>(callingUid));
                return NO_ERROR;
            }
            case andlink_probe::kTxnWho: {
                reply->writeInt32(static_cast<int32_t>(callingUid));
                reply->writeInt32(static_cast<int32_t>(callingPid));
                reply->writeInt32(static_cast<int32_t>(getuid()));
                reply->writeInt32(static_cast<int32_t>(getpid()));
                return NO_ERROR;
            }
            case andlink_probe::kTxnFdEcho: {
                int fd = data.readFileDescriptor();
                if (fd < 0) {
                    reply->writeString16(String16("fd:invalid"));
                    reply->writeInt32(-1);
                    return NO_ERROR;
                }
                std::string content = readFdContents(fd);
                // The descriptor returned by Parcel::readFileDescriptor() is
                // owned by the Parcel (fdsan); it is closed when the parcel is
                // destroyed after onTransact returns.
                std::string out = std::string("fd:") + content +
                                  "-uid-" + std::to_string(callingUid);
                reply->writeString16(String16(out.c_str()));
                reply->writeInt32(static_cast<int32_t>(callingUid));
                return NO_ERROR;
            }
            default:
                return UNKNOWN_TRANSACTION;
        }
    }

private:
    std::string mName;
};

bool addService(os::IServiceManager* sm, const char* name, const sp<IBinder>& binder) {
    binder::Status st = sm->addService(
        name, binder, false, os::IServiceManager::DUMP_FLAG_PRIORITY_DEFAULT);
    fprintf(stderr, "[svc] addService(%s) ok=%d ex=%d msg=%s\n", name,
            st.isOk() ? 1 : 0, st.exceptionCode(),
            st.exceptionMessage().c_str());
    return st.isOk();
}

}  // namespace

int main(int argc, char** argv) {
    setvbuf(stderr, nullptr, _IONBF, 0);
    const std::string mode = argc > 1 ? argv[1] : "echo";
    waitForServiceManager();
    sp<IBinder> ctx = ProcessState::self()->getContextObject(nullptr);
    sp<os::IServiceManager> sm = os::IServiceManager::asInterface(ctx);
    if (sm == nullptr) {
        fprintf(stderr, "[svc] failed to acquire IServiceManager\n");
        return 2;
    }
    if (mode == "die") {
        sp<ProbeBinder> die = sp<ProbeBinder>::make("Die");
        if (!addService(sm.get(), andlink_probe::kDieService, die)) return 3;
        ProcessState::self()->startThreadPool();
        fprintf(stderr,
                "[svc] DIE_READY pid=%d uid=%d (exiting in 3000ms)\n",
                static_cast<int>(getpid()), static_cast<int>(getuid()));
        std::this_thread::sleep_for(std::chrono::milliseconds(3000));
        fprintf(stderr, "[svc] DIE_EXITING pid=%d\n", static_cast<int>(getpid()));
        return 0;
    }
    sp<ProbeBinder> echo = sp<ProbeBinder>::make("Echo");
    if (!addService(sm.get(), andlink_probe::kEchoService, echo)) return 3;
    ProcessState::self()->startThreadPool();
    fprintf(stderr, "[svc] ECHO_READY pid=%d uid=%d\n",
            static_cast<int>(getpid()), static_cast<int>(getuid()));
    IPCThreadState::self()->joinThreadPool();
    return 0;
}
