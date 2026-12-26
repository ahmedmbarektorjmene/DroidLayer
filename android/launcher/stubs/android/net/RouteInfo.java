package android.net;

import java.net.InetAddress;

/**
 * Compile-only declaration of the hidden RouteInfo constructors. The genuine
 * framework class is resolved at runtime.
 */
public final class RouteInfo {
    public RouteInfo(IpPrefix destination, InetAddress gateway, String iface) {}

    public RouteInfo(IpPrefix destination, InetAddress gateway) {}

    public RouteInfo(IpPrefix destination) {}
}
