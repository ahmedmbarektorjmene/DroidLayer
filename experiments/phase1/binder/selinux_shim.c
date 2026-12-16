/*
 * Phase 1 Experiment C/D shim: SELinux-free libselinux replacement for the
 * unmodified Android 17 servicemanager binary.
 *
 * The host kernel in Phase 1 runs without an SELinux LSM. The original
 * servicemanager CHECKs that selinux_status_open() and getcon() succeed. This
 * shim keeps AOSP's SELinux-aware code paths intact but makes policy lookups
 * permissive and returns stable synthetic contexts. It is experiment-only:
 * production must run with a real SELinux policy (Phase 2+), or a documented
 * AOSP change.
 *
 * Exported symbols are versioned LIBSELINUX_R to match the Android 17
 * libselinux.so ABI used by /system/bin/servicemanager and libvintf.so.
 */
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>
#include <unistd.h>

#define EXPORT __attribute__((visibility("default")))

struct selabel_handle;
union selinux_callback {
    int (*func_log)(int type, const char* fmt, ...);
    int (*func_audit)(void* data, unsigned short cls, const char* fmt, ...);
    int (*func_validate)(void);
    void* generic;
};

EXPORT int selinux_status_open(int fallback) { (void)fallback; return 0; }
EXPORT int selinux_status_updated(void) { return 0; }
EXPORT int selinux_status_getenforce(void) { return 0; }
EXPORT void selinux_status_close(void) {}

static char* dup_context(const char* ctx) {
    return strdup(ctx);
}

EXPORT int getcon(char** con) {
    if (!con) return -1;
    *con = dup_context("u:r:servicemanager:s0");
    return *con ? 0 : -1;
}

EXPORT int getcon_raw(char** con) { return getcon(con); }

EXPORT int getpidcon(pid_t pid, char** con) {
    (void)pid;
    if (!con) return -1;
    *con = dup_context("u:r:untrusted_app:s0");
    return *con ? 0 : -1;
}

EXPORT int getpidcon_raw(pid_t pid, char** con) { return getpidcon(pid, con); }

EXPORT void freecon(char* con) { free(con); }
EXPORT void freeconary(char** con) { if (con) free(con); }

EXPORT struct selabel_handle* selinux_android_service_context_handle(void) {
    static int dummy;
    return (struct selabel_handle*)&dummy;
}
EXPORT struct selabel_handle* selinux_android_vendor_service_context_handle(void) {
    return selinux_android_service_context_handle();
}
EXPORT struct selabel_handle* selinux_android_hw_service_context_handle(void) {
    return selinux_android_service_context_handle();
}

EXPORT int selabel_lookup(struct selabel_handle* hnd, char** con, const char* key, int type) {
    (void)hnd; (void)key; (void)type;
    if (!con) return -1;
    *con = dup_context("u:object_r:default_android_service:s0");
    return *con ? 0 : -1;
}

EXPORT int selabel_lookup_best_match(struct selabel_handle* hnd, char** con, const char* key,
                                     char** alt, int type) {
    (void)alt;
    return selabel_lookup(hnd, con, key, type);
}

EXPORT void selabel_close(struct selabel_handle* hnd) { (void)hnd; }

/* Permissive: AOSP still calls into the hook, but this build has no policy. */
EXPORT int selinux_check_access(const char* scon, const char* tcon, const char* tclass,
                                const char* perm, void* auditdata) {
    (void)scon; (void)tcon; (void)tclass; (void)perm; (void)auditdata;
    return 0;
}

EXPORT int selinux_check_passwd_access(int perms) { (void)perms; return 0; }

EXPORT int selinux_set_callback(int type, union selinux_callback cb) {
    (void)type; (void)cb;
    return 0;
}

EXPORT int selinux_log_callback(int type, const char* fmt, ...) {
    (void)type;
    va_list ap;
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
    return 0;
}

EXPORT int selinux_vendor_log_callback(int type, const char* fmt, ...) {
    (void)type;
    va_list ap;
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
    fputc('\n', stderr);
    return 0;
}

EXPORT int security_policyvers(void) { return 33; }
EXPORT int security_getenforce(void) { return 0; }
EXPORT int selinux_getenforcemode(int* enforce) { if (enforce) *enforce = 0; return 0; }
EXPORT int is_selinux_enabled(void) { return 0; }

/* Additional permissive libselinux entry points used by framework binaries
 * (libandroid_runtime, toybox, surfaceflinger) in the Phase 1 Experiment D
 * bootstrap attempts. All policy mutations are accepted as no-ops because the
 * Phase 1 host kernel has no SELinux LSM/policy loaded. */
EXPORT int getfilecon(const char* path, char** con) { (void)path; return getcon(con); }
EXPORT int lgetfilecon(const char* path, char** con) { (void)path; return getcon(con); }
EXPORT int fgetfilecon(int fd, char** con) { (void)fd; return getcon(con); }
EXPORT int setfilecon(const char* path, const char* con) { (void)path; (void)con; return 0; }
EXPORT int lsetfilecon(const char* path, const char* con) { (void)path; (void)con; return 0; }
EXPORT int fsetfilecon(int fd, const char* con) { (void)fd; (void)con; return 0; }
EXPORT int setfscreatecon(const char* con) { (void)con; return 0; }
EXPORT int setexeccon(const char* con) { (void)con; return 0; }
EXPORT int getexeccon(char** con) { return getcon(con); }
EXPORT int getpeercon(int fd, char** con) { (void)fd; return getcon(con); }
EXPORT int matchpathcon(const char* path, unsigned int mode, char** con) { (void)path; (void)mode; return getcon(con); }
EXPORT int selabel_lookup_raw(struct selabel_handle* hnd, char** con, const char* key, int type) {
    return selabel_lookup(hnd, con, key, type);
}
EXPORT struct selabel_handle* selinux_android_file_context_handle(void) {
    return selinux_android_service_context_handle();
}
EXPORT void selinux_android_set_sehandle(const struct selabel_handle* hnd) { (void)hnd; }
EXPORT void selinux_android_seapp_context_init(void) {}
EXPORT int selinux_android_setcon(const char* con) { (void)con; return 0; }
EXPORT int selinux_android_setcontext(unsigned int uid, int isSystemServer, const char* seinfo,
                                      const char* pkgname) {
    (void)uid; (void)isSystemServer; (void)seinfo; (void)pkgname;
    return 0;
}
EXPORT int selinux_android_restorecon(const char* file, unsigned int flags) {
    (void)file; (void)flags;
    return 0;
}
EXPORT int selinux_android_restorecon_pkgdir(const char* pkgdir, const char* seinfo,
                                             unsigned int uid, unsigned int flags) {
    (void)pkgdir; (void)seinfo; (void)uid; (void)flags;
    return 0;
}
EXPORT int security_load_policy(const void* data, unsigned long len) { (void)data; (void)len; return 0; }
EXPORT int security_setenforce(int value) { (void)value; return 0; }
