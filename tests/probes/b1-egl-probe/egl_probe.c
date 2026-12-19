#include <EGL/egl.h>
#include <GLES2/gl2.h>
#include <stdio.h>
#include <string.h>

static void print_egl_error(const char *where) {
    EGLint err = eglGetError();
    printf("%s: egl error 0x%x\n", where, err);
    fflush(stdout);
}

int main(void) {
    EGLDisplay dpy = eglGetDisplay(EGL_DEFAULT_DISPLAY);
    printf("eglGetDisplay -> %p\n", (void *)dpy);
    if (dpy == EGL_NO_DISPLAY) {
        print_egl_error("eglGetDisplay");
        return 1;
    }
    EGLint major = 0, minor = 0;
    EGLBoolean ok = eglInitialize(dpy, &major, &minor);
    printf("eglInitialize -> %d (%d.%d)\n", ok, major, minor);
    if (!ok) {
        print_egl_error("eglInitialize");
        return 2;
    }
    printf("EGL_VENDOR=%s\n", eglQueryString(dpy, EGL_VENDOR));
    printf("EGL_VERSION=%s\n", eglQueryString(dpy, EGL_VERSION));
    printf("EGL_EXTENSIONS=%s\n", eglQueryString(dpy, EGL_EXTENSIONS));
    const EGLint cfg_attrs[] = {
        EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
        EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT,
        EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8,
        EGL_NONE
    };
    EGLConfig cfg = NULL;
    EGLint ncfg = 0;
    ok = eglChooseConfig(dpy, cfg_attrs, &cfg, 1, &ncfg);
    printf("eglChooseConfig -> %d ncfg=%d cfg=%p\n", ok, ncfg, (void *)cfg);
    if (!ok || ncfg < 1) {
        print_egl_error("eglChooseConfig");
        return 3;
    }
    const EGLint pb_attrs[] = { EGL_WIDTH, 16, EGL_HEIGHT, 16, EGL_NONE };
    EGLSurface surf = eglCreatePbufferSurface(dpy, cfg, pb_attrs);
    printf("eglCreatePbufferSurface -> %p\n", (void *)surf);
    if (surf == EGL_NO_SURFACE) { print_egl_error("eglCreatePbufferSurface"); return 4; }
    const EGLint ctx_attrs[] = { EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE };
    EGLContext ctx = eglCreateContext(dpy, cfg, EGL_NO_CONTEXT, ctx_attrs);
    printf("eglCreateContext -> %p\n", (void *)ctx);
    if (ctx == EGL_NO_CONTEXT) { print_egl_error("eglCreateContext"); return 5; }
    if (!eglMakeCurrent(dpy, surf, surf, ctx)) { print_egl_error("eglMakeCurrent"); return 6; }
    printf("GL_VENDOR=%s\n", glGetString(GL_VENDOR));
    printf("GL_RENDERER=%s\n", glGetString(GL_RENDERER));
    printf("GL_VERSION=%s\n", glGetString(GL_VERSION));
    glClearColor(0.25f, 0.5f, 0.75f, 1.0f);
    glClear(GL_COLOR_BUFFER_BIT);
    unsigned char px[4] = {0,0,0,0};
    glReadPixels(0, 0, 1, 1, GL_RGBA, GL_UNSIGNED_BYTE, px);
    printf("pixel=(%u,%u,%u,%u) glerr=0x%x\n", px[0], px[1], px[2], px[3], glGetError());
    eglMakeCurrent(dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    eglDestroyContext(dpy, ctx);
    eglDestroySurface(dpy, surf);
    eglTerminate(dpy);
    printf("EGL_PROBE_DONE\n");
    return 0;
}
