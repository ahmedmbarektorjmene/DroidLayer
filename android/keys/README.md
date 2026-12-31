# Android signing keys

The platform.pk8 and platform.x509.pem files are the public AOSP test platform
signing key pair from build/target/product/security/ at the pinned
android-17.0.0_r2 source revision. They are needed only to re-sign patched
preinstalled system APKs so their package signatures remain compatible with
existing Android user data.
