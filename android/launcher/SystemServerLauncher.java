package andlink.dev;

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
                            return "andlink.dev.SystemServerLauncher$WtfGuard";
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
     * Mirror ZygoteInit.prefetchStandaloneSystemServerJars() before SystemServer
     * starts. Standalone APEX jars must be cached here because ZygoteInit is not
     * executing in this standalone development launch.
     */
    private static void prefetchStandaloneSystemServerJars() throws Exception {
        String jars = System.getenv("STANDALONE_SYSTEMSERVER_JARS");
        if (jars == null || jars.isEmpty()) {
            return;
        }
        Class<?> factory =
                Class.forName("com.android.internal.os.SystemServerClassLoaderFactory");
        Method createLoader = factory.getDeclaredMethod(
                "createClassLoader", String.class, ClassLoader.class);
        createLoader.setAccessible(true);
        ClassLoader parent = SystemServerLauncher.class.getClassLoader();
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
        prefetchStandaloneSystemServerJars();
        Class<?> server = Class.forName("com.android.server.SystemServer");
        server.getMethod("main", String[].class).invoke(null, (Object) args);
    }
}
