package android.net;

import android.content.Context;
import android.os.Looper;

/**
 * Compile-only declaration of the hidden NetworkAgent class. The genuine
 * framework class is resolved at runtime.
 */
public abstract class NetworkAgent {
    public NetworkAgent(
            Context context,
            Looper looper,
            String logTag,
            NetworkCapabilities nc,
            LinkProperties lp,
            NetworkScore score,
            NetworkAgentConfig config,
            NetworkProvider provider) {}

    public Network register() {
        return null;
    }

    public void sendLinkProperties(LinkProperties linkProperties) {}

    public void sendNetworkCapabilities(NetworkCapabilities networkCapabilities) {}

    public void sendNetworkScore(NetworkScore score) {}

    public void markConnected() {}

    public void unregister() {}
}
