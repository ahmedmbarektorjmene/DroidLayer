#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef int (*status_open_t)(int);
typedef int (*getcon_t)(char **);
typedef void (*freecon_t)(char *);
typedef int (*is_enabled_t)(void);
typedef int (*getenforce_t)(void);
typedef int (*getpidcon_t)(int, char **);

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    setvbuf(stderr, NULL, _IONBF, 0);
    printf("selinux probe: start uid=%d\n", getuid());
    void *h = dlopen("/system/lib64/libselinux.so", RTLD_NOW | RTLD_LOCAL);
    printf("dlopen libselinux.so -> %p\n", h);
    if (!h) { printf("dlerror=%s\n", dlerror()); return 1; }
    status_open_t status_open = (status_open_t)dlsym(h, "selinux_status_open");
    getcon_t getcon = (getcon_t)dlsym(h, "getcon");
    freecon_t freecon = (freecon_t)dlsym(h, "freecon");
    is_enabled_t is_enabled = (is_enabled_t)dlsym(h, "is_selinux_enabled");
    getenforce_t getenforce = (getenforce_t)dlsym(h, "security_getenforce");
    getpidcon_t getpidcon = (getpidcon_t)dlsym(h, "getpidcon");
    printf("symbols status_open=%p getcon=%p freecon=%p is_enabled=%p getenforce=%p getpidcon=%p\n",
           (void *)status_open, (void *)getcon, (void *)freecon, (void *)is_enabled,
           (void *)getenforce, (void *)getpidcon);
    if (is_enabled) {
        errno = 0;
        int r = is_enabled();
        printf("is_selinux_enabled -> %d errno=%d (%s)\n", r, errno, strerror(errno));
    }
    if (status_open) {
        errno = 0;
        int r = status_open(1);
        printf("selinux_status_open(1) -> %d errno=%d (%s)\n", r, errno, strerror(errno));
    }
    if (getcon) {
        char *ctx = NULL;
        errno = 0;
        int r = getcon(&ctx);
        printf("getcon -> %d errno=%d (%s) ctx=%s\n", r, errno, strerror(errno),
               ctx ? ctx : "(null)");
        if (r == 0 && ctx && freecon) freecon(ctx);
    }
    if (getpidcon) {
        char *ctx = NULL;
        errno = 0;
        int r = getpidcon(getpid(), &ctx);
        printf("getpidcon(self) -> %d errno=%d (%s) ctx=%s\n", r, errno, strerror(errno),
               ctx ? ctx : "(null)");
        if (r == 0 && ctx && freecon) freecon(ctx);
    }
    if (getenforce) {
        errno = 0;
        int r = getenforce();
        printf("security_getenforce -> %d errno=%d (%s)\n", r, errno, strerror(errno));
    }
    printf("SELINUX_PROBE_DONE\n");
    return 0;
}
