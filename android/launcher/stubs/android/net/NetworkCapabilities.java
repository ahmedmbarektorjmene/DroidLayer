package android.net;

/**
 * Compile-only declaration of the hidden framework NetworkCapabilities.Builder.
 * The genuine framework class is resolved at runtime.
 */
public final class NetworkCapabilities {
    public static final int TRANSPORT_ETHERNET = 3;
    public static final int NET_CAPABILITY_INTERNET = 12;
    public static final int NET_CAPABILITY_NOT_RESTRICTED = 13;
    public static final int NET_CAPABILITY_TRUSTED = 14;
    public static final int NET_CAPABILITY_NOT_VPN = 15;
    public static final int NET_CAPABILITY_VALIDATED = 16;
    public static final int NET_CAPABILITY_NOT_ROAMING = 18;
    public static final int NET_CAPABILITY_NOT_VCN_MANAGED = 28;

    public static final class Builder {
        public Builder() {}

        public Builder addTransportType(int transportType) {
            return this;
        }

        public Builder addCapability(int capability) {
            return this;
        }

        public Builder setLinkUpstreamBandwidthKbps(int upKbps) {
            return this;
        }

        public Builder setLinkDownstreamBandwidthKbps(int downKbps) {
            return this;
        }

        public NetworkCapabilities build() {
            return new NetworkCapabilities();
        }
    }
}
