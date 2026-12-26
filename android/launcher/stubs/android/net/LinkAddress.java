package android.net;

import java.net.InetAddress;

/**
 * Compile-only declaration of the hidden LinkAddress constructors. The
 * genuine framework class is resolved at runtime.
 */
public class LinkAddress {
    public LinkAddress(String address) {}

    public LinkAddress(InetAddress address, int prefixLength) {}

    public InetAddress getAddress() {
        return null;
    }

    public int getPrefixLength() {
        return 0;
    }
}
