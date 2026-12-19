#include <dlfcn.h>
#include <stdio.h>
#include <stdint.h>
#include <string.h>

typedef void *EGLDisplay, *EGLConfig, *EGLContext, *EGLSurface;
typedef int32_t EGLint;
typedef unsigned int EGLBoolean, EGLenum;
typedef void (*glClearColor_t)(float,float,float,float);
typedef void (*glClear_t)(unsigned int);
typedef void (*glReadPixels_t)(int,int,int,int,unsigned int,unsigned int,void*);
typedef unsigned int (*glGetError_t)(void);

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    setvbuf(stderr, NULL, _IONBF, 0);
    printf("ANGLE_PROBE_START\n");
    void *h = dlopen("/system/lib64/libEGL_angle.so", RTLD_NOW | RTLD_GLOBAL);
    printf("dlopen libEGL_angle.so -> %p\n", h);
    if (!h) { printf("dlopen error: %s\n", dlerror()); return 1; }
    void *g = dlopen("/system/lib64/libGLESv2_angle.so", RTLD_NOW | RTLD_GLOBAL);
    printf("dlopen libGLESv2_angle.so -> %p\n", g);
    if (!g) { printf("dlopen error: %s\n", dlerror()); return 1; }
#define SYM(h,n) dlsym((h),(n))
    EGLDisplay (*pGetDisplay)(void*) = SYM(h,"eglGetDisplay");
    EGLBoolean (*pInitialize)(EGLDisplay,EGLint*,EGLint*) = SYM(h,"eglInitialize");
    EGLBoolean (*pChooseConfig)(EGLDisplay,const EGLint*,EGLConfig*,EGLint,EGLint*) = SYM(h,"eglChooseConfig");
    EGLint (*pGetError)(void) = SYM(h,"eglGetError");
    const char *(*pQueryString)(EGLDisplay,EGLint) = SYM(h,"eglQueryString");
    EGLSurface (*pCreatePbuffer)(EGLDisplay,EGLConfig,const EGLint*) = SYM(h,"eglCreatePbufferSurface");
    EGLContext (*pCreateContext)(EGLDisplay,EGLConfig,EGLContext,const EGLint*) = SYM(h,"eglCreateContext");
    EGLBoolean (*pMakeCurrent)(EGLDisplay,EGLSurface,EGLSurface,EGLContext) = SYM(h,"eglMakeCurrent");
    EGLBoolean (*pDestroySurface)(EGLDisplay,EGLSurface) = SYM(h,"eglDestroySurface");
    EGLBoolean (*pDestroyContext)(EGLDisplay,EGLContext) = SYM(h,"eglDestroyContext");
    EGLBoolean (*pTerminate)(EGLDisplay) = SYM(h,"eglTerminate");
    glClearColor_t glClearColor = SYM(g,"glClearColor");
    glClear_t glClear = SYM(g,"glClear");
    glReadPixels_t glReadPixels = SYM(g,"glReadPixels");
    glGetError_t glGetError = SYM(g,"glGetError");
    if (!pGetDisplay || !pInitialize || !pChooseConfig || !pGetError || !pQueryString ||
        !pCreatePbuffer || !pCreateContext || !pMakeCurrent || !glClearColor || !glClear ||
        !glReadPixels || !glGetError) {
        printf("missing required symbols\n");
        return 2;
    }
    EGLDisplay dpy = pGetDisplay((void*)(intptr_t)0);
    printf("ANGLE eglGetDisplay -> %p\n", (void*)dpy);
    EGLint major = 0, minor = 0;
    EGLBoolean ok = pInitialize(dpy, &major, &minor);
    printf("ANGLE eglInitialize -> %d (%d.%d)\n", ok, major, minor);
    if (!ok) { printf("ANGLE eglGetError=0x%x\n", pGetError()); return 3; }
    printf("ANGLE EGL_VENDOR=%s\n", pQueryString(dpy, 0x3053));
    printf("ANGLE EGL_VERSION=%s\n", pQueryString(dpy, 0x3054));
    const EGLint attrs[] = {
        0x3040, 0x0004,             // EGL_RENDERABLE_TYPE = OPENGL_ES2_BIT
        0x3033, 0x0001,             // EGL_SURFACE_TYPE = PBUFFER_BIT
        0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, // RGBA sizes
        0x3038                      // EGL_NONE
    };
    EGLConfig cfg = NULL; EGLint n = 0;
    ok = pChooseConfig(dpy, attrs, &cfg, 1, &n);
    printf("ANGLE eglChooseConfig -> %d n=%d cfg=%p err=0x%x\n", ok, n, (void*)cfg, pGetError());
    if (!ok || n < 1) return 4;
    const EGLint pb[] = { 0x3057, 64, 0x3056, 64, 0x3038 }; // WIDTH, HEIGHT, NONE
    EGLSurface surf = pCreatePbuffer(dpy, cfg, pb);
    printf("ANGLE eglCreatePbufferSurface -> %p err=0x%x\n", (void*)surf, pGetError());
    if (!surf) return 5;
    const EGLint ctxAttrs[] = { 0x3098, 2, 0x3038 }; // EGL_CONTEXT_CLIENT_VERSION=2
    EGLContext ctx = pCreateContext(dpy, cfg, NULL, ctxAttrs);
    printf("ANGLE eglCreateContext -> %p err=0x%x\n", (void*)ctx, pGetError());
    if (!ctx) return 6;
    if (!pMakeCurrent(dpy, surf, surf, ctx)) {
        printf("ANGLE eglMakeCurrent failed err=0x%x\n", pGetError());
        return 7;
    }
    printf("ANGLE eglMakeCurrent ok\n");
    glClearColor(0.25f, 0.5f, 0.75f, 1.0f);
    glClear(0x00004000 /* GL_COLOR_BUFFER_BIT */);
    unsigned char px[4] = {0,0,0,0};
    glReadPixels(32, 32, 1, 1, 0x1908 /* GL_RGBA */, 0x1401 /* GL_UNSIGNED_BYTE */, px);
    unsigned int gerr = glGetError();
    printf("ANGLE glReadPixels rgba=%u,%u,%u,%u glError=0x%x\n", px[0], px[1], px[2], px[3], gerr);
    int pass = (gerr == 0 && px[0] >= 62 && px[0] <= 66 &&
                px[1] >= 126 && px[1] <= 130 && px[2] >= 189 && px[2] <= 193 && px[3] == 255);
    printf("ANGLE_PIXEL_CHECK %s\n", pass ? "PASS" : "FAIL");
    pMakeCurrent(dpy, NULL, NULL, NULL);
    pDestroySurface(dpy, surf);
    pDestroyContext(dpy, ctx);
    if (pTerminate) pTerminate(dpy);
    printf("ANGLE_PROBE_DONE\n");
    return pass ? 0 : 8;
}
