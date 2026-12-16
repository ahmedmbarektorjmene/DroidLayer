#include <dlfcn.h>
#include <stdio.h>
#include <string.h>
#include <stdint.h>

typedef void *(*eglGetDisplay_t)(void *);
typedef int (*eglInitialize_t)(void *, int *, int *);
typedef int (*eglChooseConfig_t)(void *, const int *, void **, int, int *);
typedef int (*eglGetError_t)(void);
typedef const char *(*eglQueryString_t)(void *, int);
typedef void *(*eglGetProcAddress_t)(const char *);

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    setvbuf(stderr, NULL, _IONBF, 0);
    printf("ANGLE_PROBE_START\n");
    void *h = dlopen("/system/lib64/libEGL_angle.so", RTLD_NOW);
    printf("dlopen libEGL_angle.so -> %p\n", h);
    if (!h) { printf("dlopen error: %s\n", dlerror()); return 1; }
    eglGetDisplay_t pGetDisplay = (eglGetDisplay_t)dlsym(h, "eglGetDisplay");
    eglInitialize_t pInitialize = (eglInitialize_t)dlsym(h, "eglInitialize");
    eglChooseConfig_t pChooseConfig = (eglChooseConfig_t)dlsym(h, "eglChooseConfig");
    eglGetError_t pGetError = (eglGetError_t)dlsym(h, "eglGetError");
    eglQueryString_t pQueryString = (eglQueryString_t)dlsym(h, "eglQueryString");
    printf("symbols getDisplay=%p initialize=%p chooseConfig=%p queryString=%p\n",
        (void*)pGetDisplay, (void*)pInitialize, (void*)pChooseConfig, (void*)pQueryString);
    if (!pGetDisplay || !pInitialize || !pChooseConfig || !pQueryString) return 2;
    void *dpy = pGetDisplay((void*)(intptr_t)0);
    printf("ANGLE eglGetDisplay -> %p\n", dpy);
    int major = 0, minor = 0;
    int ok = pInitialize(dpy, &major, &minor);
    printf("ANGLE eglInitialize -> %d (%d.%d)\n", ok, major, minor);
    if (!ok) { printf("ANGLE eglGetError=0x%x\n", pGetError()); return 3; }
    printf("ANGLE EGL_VENDOR=%s\n", pQueryString(dpy, 0x3053));
    printf("ANGLE EGL_VERSION=%s\n", pQueryString(dpy, 0x3054));
    const int attrs[] = { 0x3040, 0x0004, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3033, 0x0001, 0x1234, 0 };
    void *cfg = NULL; int n = 0;
    ok = pChooseConfig(dpy, attrs, &cfg, 1, &n);
    printf("ANGLE eglChooseConfig -> %d n=%d cfg=%p err=0x%x\n", ok, n, cfg, pGetError());
    printf("ANGLE_PROBE_DONE\n");
    return 0;
}
