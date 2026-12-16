/*
 * Phase 1 Experiment C shim: suppress Android 17's per-node
 * FLAT_BINDER_FLAG_TXN_SECURITY_CTX request on kernels with no active SELinux.
 *
 * Two AOSP 17 paths request an LSM security context for binder nodes:
 *   1. ProcessState::becomeContextManager() uses BINDER_SET_CONTEXT_MGR_EXT
 *      with a flat_binder_object carrying FLAT_BINDER_FLAG_TXN_SECURITY_CTX.
 *   2. BBinder::setRequestingSid(true) marks a service binder object so its
 *      node requests the same flag (servicemanager calls it on "manager", and
 *      libbinder_ndk exposes AIBinder_setRequestingSid()).
 *
 * On a kernel without an active SELinux LSM, the Rust binder driver's LSM hook
 * security_secid_to_secctx() returns -EOPNOTSUPP, so transactions to such
 * nodes fail with BR_FAILED_REPLY error -95. This experiment-only interposer:
 *   - converts BINDER_SET_CONTEXT_MGR_EXT to legacy BINDER_SET_CONTEXT_MGR
 *     (flags = 0), and
 *   - makes BBinder::setRequestingSid() a no-op.
 * Production needs a real LSM/selinux policy or an AOSP/kernel change that
 * tolerates missing secctx.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdarg.h>
#include <sys/ioctl.h>
#include <linux/android/binder.h>
#include <unistd.h>


__attribute__((visibility("default")))
int ioctl(int fd, int request, ...) {
    va_list ap;
    va_start(ap, request);
    void *arg = va_arg(ap, void *);
    va_end(ap);
    static int (*real_ioctl)(int, int, ...) = 0;
    if (!real_ioctl) {
        real_ioctl = (int (*)(int, int, ...))dlsym(RTLD_NEXT, "ioctl");
        if (!real_ioctl) {
            return -1;
        }
    }
    if (request == BINDER_SET_CONTEXT_MGR_EXT) {
        int unused = 0;
        return real_ioctl(fd, BINDER_SET_CONTEXT_MGR, &unused);
    }
    return real_ioctl(fd, request, arg);
}

__attribute__((visibility("default")))
void _ZN7android7BBinder16setRequestingSidEb(void *self, int enabled) {
    (void)self;
    (void)enabled;
}

/*
 * Access::getCallingContext() in Android 17 servicemanager CHECKs that
 * IPCThreadState::getServingStackPointer() == nullptr when falling back to
 * getpidcon(), because on Android the kernel normally supplies a security
 * context via BR_TRANSACTION_SEC_CTX so no fallback is needed. Because we
 * cleared FLAT_BINDER_FLAG_TXN_SECURITY_CTX, the kernel sends plain
 * BR_TRANSACTION and libbinder calls getPidcon() while serving a transaction.
 * Returning nullptr here lets the permissive getpidcon() fallback run.
 */
__attribute__((visibility("default")))
const void *_ZNK7android14IPCThreadState22getServingStackPointerEv(const void *self) {
    (void)self;
    return 0;
}

/* hwservicemanager uses libhidlbase's HwBinder IPCThreadState, a separate
 * implementation from libbinder's IPCThreadState. */
__attribute__((visibility("default")))
const void *_ZNK7android8hardware14IPCThreadState22getServingStackPointerEv(const void *self) {
    (void)self;
    return 0;
}
