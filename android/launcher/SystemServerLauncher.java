package droidlayer.dev;

import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;

/**
 * Development entry point for launching the genuine Android SystemServer in a
 * standalone app_process process. On a device Zygote preloads the shared JNI
 * libraries and forks system_server; the sandbox uses a standalone process
 * because the host kernel has no SELinux LSM for Zygote's system_server setcon.
 * The libraries loaded here are the same ones ZygoteInit.preloadSharedLibraries
 * loads before forking system_server.
 */
public final class SystemServerLauncher {
    /**
     * Avoid reporting WTFs through ActivityManager before the dropbox service
     * exists. Log.wtf has already emitted the message and stack to logd by the
     * time the handler runs. Reporting to ActivityManager earlier recurses
     * through the missing DropBoxManager service and can never make progress.
     * Once dropbox is published, defer to the genuine RuntimeInit.wtf path.
     */
    private static void installWtfGuard() throws Exception {
        final Class<?> logClass = Class.forName("android.util.Log");
        final Class<?> handlerInterface =
                Class.forName("android.util.Log$TerribleFailureHandler");
        final Class<?> serviceManagerClass = Class.forName("android.os.ServiceManager");
        final Class<?> runtimeInitClass =
                Class.forName("com.android.internal.os.RuntimeInit");
        final Method getService = serviceManagerClass.getMethod("getService", String.class);
        final Method runtimeWtf = runtimeInitClass.getMethod(
                "wtf", String.class, Throwable.class, boolean.class);

        Object handler = Proxy.newProxyInstance(
                SystemServerLauncher.class.getClassLoader(),
                new Class<?>[] {handlerInterface},
                new InvocationHandler() {
                    @Override
                    public Object invoke(Object proxy, Method method, Object[] args)
                            throws Throwable {
                        String name = method.getName();
                        if (name.equals("onTerribleFailure")
                                && args != null && args.length >= 3) {
                            if (getService.invoke(null, "dropbox") != null) {
                                runtimeWtf.invoke(null,
                                        args[0], (Throwable) args[1], (Boolean) args[2]);
                            }
                            return null;
                        }
                        if (name.equals("toString")) {
                            return "droidlayer.dev.SystemServerLauncher$WtfGuard";
                        }
                        if (name.equals("hashCode")) {
                            return System.identityHashCode(proxy);
                        }
                        if (name.equals("equals")) {
                            return proxy == args[0];
                        }
                        return null;
                    }
                });
        logClass.getMethod("setWtfHandler", handlerInterface).invoke(null, handler);
    }

    /**
     * Mirror ZygoteInit.getOrCreateSystemServerClassLoader(). The genuine
     * Zygote creates this loader with ClassLoaderFactory.createClassLoader so
     * nativeloader attaches the shared system-server linker namespace (which
     * exposes APEX public libraries such as libartservice.so) to it.
     */
    private static ClassLoader createSystemServerClassLoader() throws Exception {
        String classpath = System.getenv("SYSTEMSERVERCLASSPATH");
        if (classpath == null || classpath.isEmpty()) {
            return SystemServerLauncher.class.getClassLoader();
        }
        Class<?> factory = Class.forName("com.android.internal.os.ClassLoaderFactory");
        Class<?> vmRuntime = Class.forName("dalvik.system.VMRuntime");
        int sdk = vmRuntime.getField("SDK_VERSION_CUR_DEVELOPMENT").getInt(null);
        String libraryPath = System.getProperty("java.library.path");
        ClassLoader parent = ClassLoader.getSystemClassLoader().getParent();
        Method createLoader = factory.getMethod("createClassLoader",
                String.class, String.class, String.class, ClassLoader.class,
                int.class, boolean.class, String.class);
        createLoader.setAccessible(true);
        return (ClassLoader) createLoader.invoke(null, classpath,
                libraryPath, libraryPath, parent, sdk, true, null);
    }

    /**
     * Mirror ZygoteInit.prefetchStandaloneSystemServerJars() before SystemServer
     * starts. Standalone APEX jars must be cached here because ZygoteInit is not
     * executing in this standalone development launch.
     */
    private static void prefetchStandaloneSystemServerJars(ClassLoader parent)
            throws Exception {
        String jars = System.getenv("STANDALONE_SYSTEMSERVER_JARS");
        if (jars == null || jars.isEmpty()) {
            return;
        }
        Class<?> factory = Class.forName(
                "com.android.internal.os.SystemServerClassLoaderFactory",
                true, parent);
        Method createLoader = factory.getDeclaredMethod(
                "createClassLoader", String.class, ClassLoader.class);
        createLoader.setAccessible(true);
        for (String jar : jars.split(":")) {
            if (!jar.isEmpty()) {
                createLoader.invoke(null, jar, parent);
            }
        }
    }

    public static void main(String[] args) throws Exception {
        System.loadLibrary("android");
        System.loadLibrary("jnigraphics");
        System.loadLibrary("perfetto_framework_jni");
        installWtfGuard();
        ClassLoader systemServerClassLoader = createSystemServerClassLoader();
        Thread.currentThread().setContextClassLoader(systemServerClassLoader);
        prefetchStandaloneSystemServerJars(systemServerClassLoader);
        HostNetworkAgent.start();
        DroidLayerAudioRouting.start();
        DroidLayerWindowManager.start();
        ClipboardBridge.start();
        Class<?> server = Class.forName(
                "com.android.server.SystemServer", true, systemServerClassLoader);
        server.getMethod("main", String[].class).invoke(null, (Object) args);
    }
}
