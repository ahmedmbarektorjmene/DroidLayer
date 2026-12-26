package android.net;

/** Compile-only declaration of hidden NetworkScore.Builder. */
public final class NetworkScore {
    public static final class Builder {
        public Builder() {}

        public Builder setLegacyInt(int score) {
            return this;
        }

        public Builder setTransportPrimary(boolean val) {
            return this;
        }

        public Builder setShouldYieldToBadWifi(boolean val) {
            return this;
        }

        public NetworkScore build() {
            return new NetworkScore();
        }
    }
}
