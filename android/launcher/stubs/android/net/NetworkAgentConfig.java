package android.net;

/** Compile-only declaration of hidden NetworkAgentConfig.Builder. */
public final class NetworkAgentConfig {
    public static final class Builder {
        public Builder() {}

        public Builder setProvisioningNotificationEnabled(boolean enabled) {
            return this;
        }

        public Builder setUnvalidatedConnectivityAcceptable(boolean acceptable) {
            return this;
        }

        public Builder setPartialConnectivityAcceptable(boolean acceptable) {
            return this;
        }

        public Builder setNat64DetectionEnabled(boolean enabled) {
            return this;
        }

        public Builder setLegacyType(int legacyType) {
            return this;
        }

        public Builder setLegacyTypeName(String legacyTypeName) {
            return this;
        }

        public NetworkAgentConfig build() {
            return new NetworkAgentConfig();
        }
    }
}
