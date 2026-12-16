#include <jni.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>

static JavaVM* g_vm = NULL;

typedef struct {
    JNIEnv* env;
    char* input;
    char* result;
} ThreadArgs;

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM* vm, void* reserved) {
    (void)reserved;
    g_vm = vm;
    return JNI_VERSION_1_6;
}

static jstring callStaticCallback(JNIEnv* env, const char* input) {
    jclass cls = (*env)->FindClass(env, "com/andlink/phase1/ArtTest");
    if (cls == NULL) return NULL;
    jmethodID mid = (*env)->GetStaticMethodID(env, cls, "onNativeCallback", "(Ljava/lang/String;)Ljava/lang/String;");
    if (mid == NULL) return NULL;
    jstring arg = (*env)->NewStringUTF(env, input);
    jstring ret = (jstring)(*env)->CallStaticObjectMethod(env, cls, mid, arg);
    return ret;
}

JNIEXPORT jint JNICALL Java_com_andlink_phase1_ArtTest_nativeAdd(JNIEnv* env, jclass cls, jint a, jint b) {
    (void)env; (void)cls;
    return a + b;
}

JNIEXPORT jstring JNICALL Java_com_andlink_phase1_ArtTest_nativeCallBack(JNIEnv* env, jclass cls, jstring input) {
    (void)cls;
    const char* s = (*env)->GetStringUTFChars(env, input, NULL);
    jstring ret = callStaticCallback(env, s);
    (*env)->ReleaseStringUTFChars(env, input, s);
    return ret;
}

static void* thread_main(void* arg) {
    ThreadArgs* ta = (ThreadArgs*)arg;
    JNIEnv* env = NULL;
    JavaVMAttachArgs a;
    a.version = JNI_VERSION_1_6;
    a.name = "jni-native-thread";
    a.group = NULL;
    if ((*g_vm)->AttachCurrentThread(g_vm, &env, &a) != JNI_OK) {
        ta->result = strdup("attach-failed");
        return NULL;
    }
    jstring ret = callStaticCallback(env, ta->input);
    if (ret != NULL) {
        const char* s = (*env)->GetStringUTFChars(env, ret, NULL);
        ta->result = strdup(s ? s : "null-string");
        if (s) (*env)->ReleaseStringUTFChars(env, ret, s);
    } else {
        ta->result = strdup("callback-failed");
    }
    (*g_vm)->DetachCurrentThread(g_vm);
    return NULL;
}

JNIEXPORT jstring JNICALL Java_com_andlink_phase1_ArtTest_nativeStartThreadAndCallBack(JNIEnv* env, jclass cls, jstring input) {
    (void)cls;
    const char* s = (*env)->GetStringUTFChars(env, input, NULL);
    ThreadArgs ta;
    ta.env = env;
    ta.input = strdup(s ? s : "");
    ta.result = NULL;
    (*env)->ReleaseStringUTFChars(env, input, s);
    pthread_t th;
    pthread_create(&th, NULL, thread_main, &ta);
    pthread_join(th, NULL);
    jstring ret = (*env)->NewStringUTF(env, ta.result ? ta.result : "no-result");
    free(ta.input);
    free(ta.result);
    return ret;
}

JNIEXPORT jstring JNICALL Java_com_andlink_phase1_ArtTest_nativeVmInfo(JNIEnv* env, jclass cls) {
    (void)cls;
    char buf[128];
    snprintf(buf, sizeof buf, "JNI_OnLoad=%s JNIEnv=%p", g_vm ? "called" : "missing", (void*)env);
    return (*env)->NewStringUTF(env, buf);
}
