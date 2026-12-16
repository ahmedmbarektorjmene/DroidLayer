# Appendix A - Android 17 AOSP project list (from official manifest)

Generated during Phase 0 research on 2026-12-16 from the official AOSP manifest fetched from `https://android.googlesource.com/platform/manifest/+/refs/tags/android-17.0.0_r2/default.xml`.

- Manifest tag: `android-17.0.0_r2` (manifest repository branch ref `refs/heads/android-17.0.0_r2` = `8946a827cad2f74782fc4aa96ce9196e56a40d15`).
- Moving-channel reference checked at the same time: `refs/heads/android-latest-release` = `4d72de2fe043005a7b716283d562c4211bd9f02c`; its default.xml sets `default revision="android17-qpr2-release"` and contains the same 1,089 project paths.
- Project count: **1,089**. Remote: `aosp`, fetch `..` (resolved against platform/manifest to https://android.googlesource.com/platform/<name>).
- Release facts read from the tree: `RELEASE_PLATFORM_SDK_VERSION_FULL = "37.2"`, release config `cp4a`, SDK extension `24` (from build/release/flag_values/cp4a at the tag).
- This appendix is the complete manifest inventory. The runtime does not consume all 1,089 projects directly; the Phase 0 report identifies the core build/runtime subset and the lock-file approach.

## Counts by top-level path

| Top-level path | Projects |
|---|---:|
| `external` | 549 |
| `packages` | 163 |
| `system` | 88 |
| `prebuilts` | 79 |
| `tools` | 37 |
| `frameworks` | 36 |
| `hardware` | 27 |
| `device` | 26 |
| `kernel` | 25 |
| `trusty` | 22 |
| `test` | 15 |
| `build` | 5 |
| `bootable` | 4 |
| `developers` | 2 |
| `art` | 1 |
| `bionic` | 1 |
| `cts` | 1 |
| `dalvik` | 1 |
| `development` | 1 |
| `libcore` | 1 |
| `libnativehelper` | 1 |
| `pdk` | 1 |
| `platform_testing` | 1 |
| `sdk` | 1 |
| `toolchain` | 1 |

## Full inventory

Columns: project path in the checkout, Git project name on android.googlesource.com, manifest groups (empty = default), and manifest extras (clone-depth, copyfile/linkfile).

| Path | Name | Groups | Extras |
|---|---|---|---|
| `art` | `platform/art` | pdk |  |
| `bionic` | `platform/bionic` | pdk |  |
| `bootable/deprecated-ota` | `platform/bootable/deprecated-ota` | pdk-cw,pdk-arsp-ag-sot,pdk-arsp-common |  |
| `bootable/libbootloader` | `platform/bootable/libbootloader` | vts,pdk |  |
| `bootable/prebuilts` | `platform/bootable/prebuilts` | vts,pdk |  |
| `bootable/recovery` | `platform/bootable/recovery` | pdk |  |
| `build/blueprint` | `platform/build/blueprint` | pdk,tradefed |  |
| `build/make` | `platform/build` | pdk,sysui-studio | linkfile CleanSpec.mk -> build/CleanSpec.mk; linkfile buildspec.mk.default -> build/buildspec.mk.default; linkfile core -> build/core; linkfile envsetup.sh -> build/envsetup.sh; linkfile target -> build/target; linkfile tools -> build/tools |
| `build/pesto` | `platform/build/pesto` | pdk |  |
| `build/release` | `platform/build/release` | pdk,tradefed,sysui-studio |  |
| `build/soong` | `platform/build/soong` | pdk,tradefed,sysui-studio | linkfile root.bp -> Android.bp; linkfile bootstrap.bash -> bootstrap.bash |
| `cts` | `platform/cts` | cts,pdk-cw-fs,pdk-fs |  |
| `dalvik` | `platform/dalvik` | pdk-cw-fs,pdk-fs |  |
| `developers/build` | `platform/developers/build` | developers,pdk |  |
| `developers/samples/android` | `platform/developers/samples/android` | developers |  |
| `development` | `platform/development` | developers,pdk-cw-fs,pdk-fs,sysui-studio |  |
| `device/amlogic/yukawa` | `device/amlogic/yukawa` | device,yukawa,pdk |  |
| `device/amlogic/yukawa-kernel` | `device/amlogic/yukawa-kernel` | device,yukawa,pdk | depth=2 |
| `device/common` | `device/common` | pdk-cw-fs,pdk |  |
| `device/generic/arm64` | `device/generic/arm64` | pdk |  |
| `device/generic/armv7-a-neon` | `device/generic/armv7-a-neon` | pdk |  |
| `device/generic/art` | `device/generic/art` | pdk |  |
| `device/generic/car` | `device/generic/car` | pdk |  |
| `device/generic/common` | `device/generic/common` | pdk |  |
| `device/generic/goldfish` | `device/generic/goldfish` | pdk |  |
| `device/generic/trusty` | `device/generic/trusty` | pdk |  |
| `device/generic/x86` | `device/generic/x86` | pdk |  |
| `device/generic/x86_64` | `device/generic/x86_64` | pdk |  |
| `device/google/atv` | `device/google/atv` | device,broadcom_pdk,generic_fs,pdk |  |
| `device/google/common/etm` | `device/google/common/etm` | device | depth=1 |
| `device/google/contexthub` | `device/google/contexthub` | device,pdk |  |
| `device/google/cuttlefish` | `device/google/cuttlefish` | device,pdk |  |
| `device/google/cuttlefish_prebuilts` | `device/google/cuttlefish_prebuilts` | device,pdk | depth=1 |
| `device/google/cuttlefish_vmm` | `device/google/cuttlefish_vmm` | device,pdk | depth=1 |
| `device/google/sdv` | `device/google/sdv` | swcar,pdk | depth=1 |
| `device/google/sdv_display_safety` | `device/google/sdv_display_safety` | swcar,pdk | depth=1 |
| `device/google_car` | `device/google_car` | pdk |  |
| `device/linaro/dragonboard` | `device/linaro/dragonboard` | device,dragonboard,pdk |  |
| `device/linaro/dragonboard-kernel` | `device/linaro/dragonboard-kernel` | device,dragonboard,pdk | depth=1 |
| `device/linaro/hikey` | `device/linaro/hikey` | device,hikey,pdk |  |
| `device/linaro/hikey-kernel` | `device/linaro/hikey-kernel` | device,hikey,pdk | depth=1 |
| `device/sample` | `device/sample` | pdk |  |
| `external/AFLplusplus` | `platform/external/AFLplusplus` | pdk |  |
| `external/FP16` | `platform/external/FP16` | pdk |  |
| `external/FXdiv` | `platform/external/FXdiv` | pdk |  |
| `external/Little-CMS` | `platform/external/Little-CMS` | pdk |  |
| `external/MPAndroidChart` | `platform/external/MPAndroidChart` | pdk |  |
| `external/OpenCL-CLHPP` | `platform/external/OpenCL-CLHPP` | pdk |  |
| `external/OpenCL-CTS` | `platform/external/OpenCL-CTS` | pdk |  |
| `external/OpenCL-Headers` | `platform/external/OpenCL-Headers` | pdk |  |
| `external/OpenCL-ICD-Loader` | `platform/external/OpenCL-ICD-Loader` | pdk |  |
| `external/OpenCSD` | `platform/external/OpenCSD` | pdk |  |
| `external/SPIRV-Headers` | `platform/external/SPIRV-Headers` | pdk |  |
| `external/SPIRV-Tools` | `platform/external/SPIRV-Tools` | pdk |  |
| `external/TestParameterInjector` | `platform/external/TestParameterInjector` | pdk |  |
| `external/XMP-Toolkit-SDK` | `platform/external/XMP-Toolkit-SDK` | pdk |  |
| `external/XNNPACK` | `platform/external/XNNPACK` | pdk |  |
| `external/aac` | `platform/external/aac` | pdk |  |
| `external/abseil-cpp` | `platform/external/abseil-cpp` | pdk |  |
| `external/accessibility-test-framework` | `platform/external/accessibility-test-framework` | pdk |  |
| `external/accompanist` | `platform/external/accompanist` | pdk |  |
| `external/acpica` | `platform/external/acpica` | pdk |  |
| `external/android-browser-helper` | `platform/external/android-browser-helper` | pdk |  |
| `external/android-key-attestation` | `platform/external/android-key-attestation` | pdk |  |
| `external/android_onboarding` | `platform/external/android_onboarding` | pdk-fs |  |
| `external/androidplot` | `platform/external/androidplot` | pdk |  |
| `external/angle` | `platform/external/angle` | pdk |  |
| `external/animal-sniffer` | `platform/external/animal-sniffer` | pdk |  |
| `external/anonymous-counting-tokens` | `platform/external/anonymous-counting-tokens` | pdk |  |
| `external/antlr` | `platform/external/antlr` | pdk |  |
| `external/apache-commons-bcel` | `platform/external/apache-commons-bcel` | pdk |  |
| `external/apache-commons-compress` | `platform/external/apache-commons-compress` | pdk |  |
| `external/apache-commons-exec` | `platform/external/apache-commons-exec` | pdk |  |
| `external/apache-commons-io` | `platform/external/apache-commons-io` | pdk |  |
| `external/apache-commons-lang` | `platform/external/apache-commons-lang` | pdk |  |
| `external/apache-commons-math` | `platform/external/apache-commons-math` | pdk |  |
| `external/apache-harmony` | `platform/external/apache-harmony` | pdk |  |
| `external/apache-http` | `platform/external/apache-http` | pdk |  |
| `external/apache-velocity-engine` | `platform/external/apache-velocity-engine` | pdk |  |
| `external/apache-xml` | `platform/external/apache-xml` | pdk |  |
| `external/arm-neon-tests` | `platform/external/arm-neon-tests` | vendor,pdk-arsp-ag-sot,pdk-arsp-common |  |
| `external/arm-optimized-routines` | `platform/external/arm-optimized-routines` | pdk |  |
| `external/arm-trusted-firmware` | `platform/external/arm-trusted-firmware` | pdk |  |
| `external/auto` | `platform/external/auto` | pdk |  |
| `external/avb` | `platform/external/avb` | pdk |  |
| `external/aws-crt-java` | `platform/external/aws-crt-java` | pdk,tradefed |  |
| `external/aws-eventstream-java` | `platform/external/aws-eventstream-java` | pdk,tradefed |  |
| `external/aws-sdk-java-v2` | `platform/external/aws-sdk-java-v2` | pdk,tradefed |  |
| `external/bazelbuild-remote-apis` | `platform/external/bazelbuild-remote-apis` | pdk,tradefed |  |
| `external/bc` | `platform/external/bc` | pdk |  |
| `external/bcc` | `platform/external/bcc` | pdk |  |
| `external/blktrace` | `platform/external/blktrace` | pdk |  |
| `external/boringssl` | `platform/external/boringssl` | pdk |  |
| `external/bouncycastle` | `platform/external/bouncycastle` | pdk |  |
| `external/bpftool` | `platform/external/bpftool` | pdk |  |
| `external/brotli` | `platform/external/brotli` | pdk |  |
| `external/bsdiff` | `platform/external/bsdiff` | pdk |  |
| `external/bzip2` | `platform/external/bzip2` | pdk |  |
| `external/cairo` | `platform/external/cairo` | pdk |  |
| `external/caliper` | `platform/external/caliper` | pdk |  |
| `external/capstone` | `platform/external/capstone` | pdk |  |
| `external/cblas` | `platform/external/cblas` | pdk |  |
| `external/cbor-java` | `platform/external/cbor-java` | pdk |  |
| `external/chromium-trace` | `platform/external/chromium-trace` | pdk |  |
| `external/chromium-webview` | `platform/external/chromium-webview` | pdk | depth=1 |
| `external/chromiumos-config` | `platform/external/chromiumos-config` | pdk | depth=1 |
| `external/clang` | `platform/external/clang` | pdk |  |
| `external/cldr` | `platform/external/cldr` | pdk |  |
| `external/clpeak` | `platform/external/clpeak` | pdk |  |
| `external/clspv` | `platform/external/clspv` | pdk |  |
| `external/clvk` | `platform/external/clvk` | pdk |  |
| `external/cn-cbor` | `platform/external/cn-cbor` | pdk |  |
| `external/combo-breaker` | `platform/external/combo-breaker` | pdk,sysui-studio |  |
| `external/compiler-rt` | `platform/external/compiler-rt` | pdk |  |
| `external/connectedappssdk` | `platform/external/connectedappssdk` | pdk |  |
| `external/conscrypt` | `platform/external/conscrypt` | pdk |  |
| `external/coreboot` | `platform/external/coreboot` | pdk |  |
| `external/cpu_features` | `platform/external/cpu_features` | pdk |  |
| `external/cpuinfo` | `platform/external/cpuinfo` | pdk |  |
| `external/cronet` | `platform/external/cronet` | pdk |  |
| `external/crosvm` | `platform/external/crosvm` | pdk |  |
| `external/curl` | `platform/external/curl` | pdk |  |
| `external/dagger2` | `platform/external/dagger2` | pdk |  |
| `external/deqp` | `platform/external/deqp` | pdk-fs,pdk-cw-tvc |  |
| `external/deqp-deps/SPIRV-Headers` | `platform/external/deqp-deps/SPIRV-Headers` | pdk-fs,pdk-cw-tvc |  |
| `external/deqp-deps/SPIRV-Tools` | `platform/external/deqp-deps/SPIRV-Tools` | pdk-fs,pdk-cw-tvc |  |
| `external/deqp-deps/amber` | `platform/external/deqp-deps/amber` | pdk-fs,pdk-cw-tvc |  |
| `external/deqp-deps/glslang` | `platform/external/deqp-deps/glslang` | pdk-fs,pdk-cw-tvc |  |
| `external/dexmaker` | `platform/external/dexmaker` | pdk |  |
| `external/dlmalloc` | `platform/external/dlmalloc` | pdk |  |
| `external/dng_sdk` | `platform/external/dng_sdk` | pdk |  |
| `external/dnsmasq` | `platform/external/dnsmasq` | pdk |  |
| `external/doclava` | `platform/external/doclava` | pdk |  |
| `external/dokka` | `platform/external/dokka` | pdk |  |
| `external/double-conversion` | `platform/external/double-conversion` | pdk |  |
| `external/downloader` | `platform/external/downloader` | pdk |  |
| `external/drm_hwcomposer` | `platform/external/drm_hwcomposer` | drm_hwcomposer,pdk-fs |  |
| `external/dtc` | `platform/external/dtc` | pdk |  |
| `external/dynamic_depth` | `platform/external/dynamic_depth` | pdk |  |
| `external/e2fsprogs` | `platform/external/e2fsprogs` | pdk |  |
| `external/easymock` | `platform/external/easymock` | pdk |  |
| `external/eigen` | `platform/external/eigen` | pdk |  |
| `external/elfutils` | `platform/external/elfutils` | pdk |  |
| `external/emboss` | `platform/external/emboss` | pdk |  |
| `external/emma` | `platform/external/emma` | pdk |  |
| `external/epson-inkjet-printer-escpr` | `platform/external/epson-inkjet-printer-escpr` | pdk |  |
| `external/erofs-utils` | `platform/external/erofs-utils` | pdk |  |
| `external/error_prone` | `platform/external/error_prone` | pdk |  |
| `external/escapevelocity` | `platform/external/escapevelocity` | pdk |  |
| `external/ethtool` | `platform/external/ethtool` | pdk |  |
| `external/exfatprogs` | `platform/external/exfatprogs` | pdk |  |
| `external/exoplayer` | `platform/external/exoplayer` | pdk |  |
| `external/expat` | `platform/external/expat` | pdk |  |
| `external/f2fs-tools` | `platform/external/f2fs-tools` | pdk |  |
| `external/failsafe` | `platform/external/failsafe` | pdk |  |
| `external/fastrpc` | `platform/external/fastrpc` | pdk |  |
| `external/fdlibm` | `platform/external/fdlibm` | pdk |  |
| `external/fec` | `platform/external/fec` | pdk |  |
| `external/federated-compute` | `platform/external/federated-compute` | pdk |  |
| `external/ff-a-acs` | `platform/external/ff-a-acs` | pdk |  |
| `external/fft2d` | `platform/external/fft2d` | pdk |  |
| `external/fhir/spec/r4` | `platform/external/fhir/spec/r4` | pdk |  |
| `external/fio` | `platform/external/fio` | pdk |  |
| `external/firebase-messaging` | `platform/external/firebase-messaging` | pdk |  |
| `external/flac` | `platform/external/flac` | pdk |  |
| `external/flashrom` | `platform/external/flashrom` | pdk |  |
| `external/flatbuffers` | `platform/external/flatbuffers` | pdk |  |
| `external/fmtlib` | `platform/external/fmtlib` | pdk |  |
| `external/fonttools` | `platform/external/fonttools` | pdk |  |
| `external/freetype` | `platform/external/freetype` | pdk |  |
| `external/fsck_msdos` | `platform/external/fsck_msdos` | pdk |  |
| `external/fsverity-utils` | `platform/external/fsverity-utils` | pdk |  |
| `external/gemmlowp` | `platform/external/gemmlowp` | pdk |  |
| `external/geojson-jackson` | `platform/external/geojson-jackson` | pdk |  |
| `external/geonames` | `platform/external/geonames` | pdk |  |
| `external/gf-fonts` | `platform/external/gf-fonts` | pdk |  |
| `external/gflags` | `platform/external/gflags` | pdk |  |
| `external/giflib` | `platform/external/giflib` | pdk,qcom_msm8x26 |  |
| `external/glide` | `platform/external/glide` | pdk |  |
| `external/glslang` | `platform/external/glslang` | pdk |  |
| `external/gmmlib` | `platform/external/gmmlib` | pdk |  |
| `external/go-cmp` | `platform/external/go-cmp` | pdk |  |
| `external/golang-protobuf` | `platform/external/golang-protobuf` | pdk |  |
| `external/google-auth-library-java` | `platform/external/google-auth-library-java` | pdk,tradefed |  |
| `external/google-benchmark` | `platform/external/google-benchmark` | pdk |  |
| `external/google-breakpad` | `platform/external/google-breakpad` | pdk-cw-fs,pdk-fs |  |
| `external/google-cloud-java` | `platform/external/google-cloud-java` | pdk,tradefed |  |
| `external/google-fruit` | `platform/external/google-fruit` | pdk |  |
| `external/google-highway` | `platform/external/google-highway` | pdk |  |
| `external/google-java-format` | `platform/external/google-java-format` | pdk |  |
| `external/google-smali` | `platform/external/google-smali` | pdk |  |
| `external/googleapis` | `platform/external/googleapis` | pdk,tradefed |  |
| `external/googletest` | `platform/external/googletest` | pdk |  |
| `external/gptfdisk` | `platform/external/gptfdisk` | pdk |  |
| `external/grpc-grpc` | `platform/external/grpc-grpc` | pdk,tradefed |  |
| `external/grpc-grpc-java` | `platform/external/grpc-grpc-java` | pdk,tradefed |  |
| `external/gsc-utils` | `platform/external/gsc-utils` | pdk |  |
| `external/gson` | `platform/external/gson` | pdk,tradefed |  |
| `external/gturri-aXMLRPC` | `platform/external/gturri-aXMLRPC` | pdk |  |
| `external/gturri-jISO8601` | `platform/external/gturri-jISO8601` | pdk |  |
| `external/guava` | `platform/external/guava` | pdk |  |
| `external/guice` | `platform/external/guice` | pdk |  |
| `external/gwp_asan` | `platform/external/gwp_asan` | pdk |  |
| `external/hafnium` | `platform/external/hafnium` | pdk |  |
| `external/hamcrest` | `platform/external/hamcrest` | pdk |  |
| `external/harfbuzz_ng` | `platform/external/harfbuzz_ng` | pdk,qcom_msm8x26 |  |
| `external/hplip` | `platform/external/hplip` | pdk |  |
| `external/hyphenation-patterns` | `platform/external/hyphenation-patterns` | pdk |  |
| `external/iamf_tools` | `platform/external/iamf_tools` | pdk |  |
| `external/icing` | `platform/external/icing` | pdk |  |
| `external/icu` | `platform/external/icu` | pdk |  |
| `external/igt-gpu-tools` | `platform/external/igt-gpu-tools` | pdk |  |
| `external/image_io` | `platform/external/image_io` | pdk |  |
| `external/impress-prebuilts` | `platform/external/impress-prebuilts` | swcar,pdk |  |
| `external/ims` | `platform/external/ims` | pdk |  |
| `external/intel-linux-microcode-data-files` | `platform/external/intel-linux-microcode-data-files` | pdk |  |
| `external/intel-pmt-metadata` | `platform/external/intel-pmt-metadata` | pdk |  |
| `external/iperf3` | `platform/external/iperf3` | pdk |  |
| `external/iproute2` | `platform/external/iproute2` | pdk |  |
| `external/iptables` | `platform/external/iptables` | pdk |  |
| `external/iputils` | `platform/external/iputils` | pdk |  |
| `external/iw` | `platform/external/iw` | pdk |  |
| `external/jackson-annotations` | `platform/external/jackson-annotations` | pdk |  |
| `external/jackson-core` | `platform/external/jackson-core` | pdk |  |
| `external/jackson-databind` | `platform/external/jackson-databind` | pdk |  |
| `external/jacoco` | `platform/external/jacoco` | pdk |  |
| `external/jakarta.inject` | `platform/external/jakarta.inject` | pdk |  |
| `external/jarjar` | `platform/external/jarjar` | pdk |  |
| `external/java-diff-utils` | `platform/external/java-diff-utils` | pdk |  |
| `external/javaparser` | `platform/external/javaparser` | pdk |  |
| `external/javapoet` | `platform/external/javapoet` | pdk |  |
| `external/javasqlite` | `platform/external/javasqlite` | pdk |  |
| `external/javassist` | `platform/external/javassist` | pdk |  |
| `external/jazzer-api` | `platform/external/jazzer-api` | pdk |  |
| `external/jcommander` | `platform/external/jcommander` | pdk |  |
| `external/jctools` | `platform/external/jctools` | pdk |  |
| `external/jemalloc_new` | `platform/external/jemalloc_new` | pdk |  |
| `external/jetpack-camera-app` | `platform/external/jetpack-camera-app` | pdk |  |
| `external/jimfs` | `platform/external/jimfs` | pdk |  |
| `external/jipp` | `platform/external/jipp` | pdk |  |
| `external/jline` | `platform/external/jline` | pdk,tradefed,pdk-fs |  |
| `external/jmustache` | `platform/external/jmustache` | pdk |  |
| `external/jsilver` | `platform/external/jsilver` | pdk |  |
| `external/jsmn` | `platform/external/jsmn` | pdk |  |
| `external/json-schema-validator` | `platform/external/json-schema-validator` | pdk |  |
| `external/jsoncpp` | `platform/external/jsoncpp` | pdk |  |
| `external/jsoup` | `platform/external/jsoup` | pdk |  |
| `external/jspecify` | `platform/external/jspecify` | pdk |  |
| `external/jsr305` | `platform/external/jsr305` | pdk |  |
| `external/jsr330` | `platform/external/jsr330` | pdk |  |
| `external/junit` | `platform/external/junit` | pdk |  |
| `external/junit-params` | `platform/external/junit-params` | pdk |  |
| `external/jxmpp` | `platform/external/jxmpp` | pdk |  |
| `external/kernel-headers` | `platform/external/kernel-headers` | pdk |  |
| `external/keyattestation` | `platform/external/keyattestation` | pdk |  |
| `external/kmod` | `platform/external/kmod` | pdk |  |
| `external/kotlin-compose-compiler` | `platform/external/kotlin-compose-compiler` | pdk |  |
| `external/kotlin.metadata` | `platform/external/kotlin.metadata` | pdk |  |
| `external/kotlinc` | `platform/external/kotlinc` | pdk |  |
| `external/kotlinpoet` | `platform/external/kotlinpoet` | pdk |  |
| `external/kotlinx.atomicfu` | `platform/external/kotlinx.atomicfu` | pdk |  |
| `external/kotlinx.coroutines` | `platform/external/kotlinx.coroutines` | pdk |  |
| `external/kotlinx.metadata` | `platform/external/kotlinx.metadata` | pdk |  |
| `external/kotlinx.serialization` | `platform/external/kotlinx.serialization` | pdk |  |
| `external/ksoap2` | `platform/external/ksoap2` | pdk |  |
| `external/ksp` | `platform/external/ksp` | pdk |  |
| `external/ktfmt` | `platform/external/ktfmt` | pdk,sysui-studio |  |
| `external/leakcanary2` | `platform/external/leakcanary2` | pdk |  |
| `external/leveldb` | `platform/external/leveldb` | pdk |  |
| `external/lfi/disarm` | `platform/external/lfi/disarm` | pdk |  |
| `external/lfi/fadec` | `platform/external/lfi/fadec` | pdk |  |
| `external/lfi/lfi-bind` | `platform/external/lfi/lfi-bind` | pdk |  |
| `external/lfi/lfi-runtime` | `platform/external/lfi/lfi-runtime` | pdk |  |
| `external/lfi/lfi-verifier` | `platform/external/lfi/lfi-verifier` | pdk |  |
| `external/lfi/rlbox` | `platform/external/lfi/rlbox` | pdk |  |
| `external/lfi/rlbox-lfi` | `platform/external/lfi/rlbox-lfi` | pdk |  |
| `external/libaom` | `platform/external/libaom` | pdk |  |
| `external/libavc` | `platform/external/libavc` | pdk |  |
| `external/libbackup` | `platform/external/libbackup` | pdk |  |
| `external/libbpf` | `platform/external/libbpf` | pdk |  |
| `external/libbrillo` | `platform/external/libbrillo` | pdk |  |
| `external/libburnia/libburn` | `platform/external/libburnia/libburn` | pdk |  |
| `external/libburnia/libisoburn` | `platform/external/libburnia/libisoburn` | pdk |  |
| `external/libburnia/libisofs` | `platform/external/libburnia/libisofs` | pdk |  |
| `external/libcamera` | `platform/external/libcamera` | pdk |  |
| `external/libcap` | `platform/external/libcap` | pdk |  |
| `external/libcap-ng` | `platform/external/libcap-ng` | pdk |  |
| `external/libchrome` | `platform/external/libchrome` | pdk |  |
| `external/libchrome-gestures` | `platform/external/libchrome-gestures` | pdk |  |
| `external/libconfig` | `platform/external/libconfig` | pdk |  |
| `external/libcups` | `platform/external/libcups` | pdk-cw-fs,pdk-fs |  |
| `external/libcupsfilters` | `platform/external/libcupsfilters` | pdk |  |
| `external/libcxx` | `platform/external/libcxx` | pdk |  |
| `external/libcxxabi` | `platform/external/libcxxabi` | pdk |  |
| `external/libdav1d` | `platform/external/libdav1d` | pdk |  |
| `external/libdisplay-info` | `platform/external/libdisplay-info` | pdk |  |
| `external/libdivsufsort` | `platform/external/libdivsufsort` | pdk |  |
| `external/libdrm` | `platform/external/libdrm` | pdk |  |
| `external/libese` | `platform/external/libese` | pdk |  |
| `external/libevent` | `platform/external/libevent` | pdk |  |
| `external/libexif` | `platform/external/libexif` | pdk |  |
| `external/libffi` | `platform/external/libffi` | pdk |  |
| `external/libfuse` | `platform/external/libfuse` | pdk |  |
| `external/libgav1` | `platform/external/libgav1` | pdk |  |
| `external/libgsm` | `platform/external/libgsm` | pdk |  |
| `external/libhevc` | `platform/external/libhevc` | pdk |  |
| `external/libjpeg-turbo` | `platform/external/libjpeg-turbo` | pdk |  |
| `external/libjxl` | `platform/external/libjxl` | pdk |  |
| `external/libkmsxx` | `platform/external/libkmsxx` | pdk |  |
| `external/liblc3` | `platform/external/liblc3` | pdk |  |
| `external/libldac` | `platform/external/libldac` | pdk |  |
| `external/libmnl` | `platform/external/libmnl` | pdk |  |
| `external/libmonet` | `platform/external/libmonet` | pdk,sysui-studio |  |
| `external/libmpeg2` | `platform/external/libmpeg2` | pdk |  |
| `external/libnetfilter_conntrack` | `platform/external/libnetfilter_conntrack` | pdk |  |
| `external/libnfnetlink` | `platform/external/libnfnetlink` | pdk |  |
| `external/libnl` | `platform/external/libnl` | pdk |  |
| `external/libogg` | `platform/external/libogg` | pdk |  |
| `external/libopenapv` | `platform/external/libopenapv` | pdk |  |
| `external/libopus` | `platform/external/libopus` | pdk |  |
| `external/libpalmrejection` | `platform/external/libpalmrejection` | pdk |  |
| `external/libpcap` | `platform/external/libpcap` | pdk |  |
| `external/libpciaccess` | `platform/external/libpciaccess` | pdk |  |
| `external/libphonenumber` | `platform/external/libphonenumber` | pdk |  |
| `external/libpng` | `platform/external/libpng` | pdk |  |
| `external/libppd` | `platform/external/libppd` | pdk |  |
| `external/libprotobuf-mutator` | `platform/external/libprotobuf-mutator` | pdk |  |
| `external/libsrtp2` | `platform/external/libsrtp2` | pdk |  |
| `external/libtextclassifier` | `platform/external/libtextclassifier` | pdk |  |
| `external/libtraceevent` | `platform/external/libtraceevent` | pdk |  |
| `external/libtracefs` | `platform/external/libtracefs` | pdk |  |
| `external/libudev-zero` | `platform/external/libudev-zero` | pdk |  |
| `external/libultrahdr` | `platform/external/libultrahdr` | pdk |  |
| `external/liburing` | `platform/external/liburing` | pdk |  |
| `external/libusb` | `platform/external/libusb` | pdk |  |
| `external/libutf` | `platform/external/libutf` | pdk |  |
| `external/libva` | `platform/external/libva` | pdk |  |
| `external/libva-utils` | `platform/external/libva-utils` | pdk |  |
| `external/libvpx` | `platform/external/libvpx` | pdk |  |
| `external/libwebm` | `platform/external/libwebm` | pdk |  |
| `external/libwebsockets` | `platform/external/libwebsockets` | pdk |  |
| `external/libxaac` | `platform/external/libxaac` | pdk |  |
| `external/libxkbcommon` | `platform/external/libxkbcommon` | pdk |  |
| `external/libxml2` | `platform/external/libxml2` | pdk,libxml2 |  |
| `external/libyaml` | `platform/external/libyaml` | pdk |  |
| `external/libyuv` | `platform/external/libyuv` | pdk,libyuv |  |
| `external/licenseclassifier` | `platform/external/licenseclassifier` | pdk |  |
| `external/linux-firmware` | `platform/external/linux-firmware` | pdk |  |
| `external/linux-kselftest` | `platform/external/linux-kselftest` | vts,pdk | depth=1 |
| `external/llvm` | `platform/external/llvm` | pdk |  |
| `external/llvm-libc` | `platform/external/llvm-libc` | pdk |  |
| `external/lottie` | `platform/external/lottie` | pdk |  |
| `external/ltp` | `platform/external/ltp` | vts,pdk |  |
| `external/lua` | `platform/external/lua` | pdk |  |
| `external/lz4` | `platform/external/lz4` | pdk |  |
| `external/lzma` | `platform/external/lzma` | pdk |  |
| `external/marisa-trie` | `platform/external/marisa-trie` | pdk |  |
| `external/mbedtls` | `platform/external/mbedtls` | pdk |  |
| `external/mesa3d` | `platform/external/mesa3d` | pdk-cw-fs,pdk-fs |  |
| `external/mime-support` | `platform/external/mime-support` | pdk |  |
| `external/minidns` | `platform/external/minidns` | pdk |  |
| `external/minigbm` | `platform/external/minigbm` | pdk |  |
| `external/minijail` | `platform/external/minijail` | pdk |  |
| `external/mksh` | `platform/external/mksh` | pdk |  |
| `external/ml_dtypes` | `platform/external/ml_dtypes` | pdk |  |
| `external/mobile-data-download` | `platform/external/mobile-data-download` | pdk |  |
| `external/mobly-bundled-snippets` | `platform/external/mobly-bundled-snippets` | pdk |  |
| `external/mobly-snippet-lib` | `platform/external/mobly-snippet-lib` | pdk |  |
| `external/mockftpserver` | `platform/external/mockftpserver` | pdk |  |
| `external/mockito` | `platform/external/mockito` | pdk |  |
| `external/mockito-kotlin` | `platform/external/mockito-kotlin` | pdk |  |
| `external/mockwebserver` | `platform/external/mockwebserver` | pdk |  |
| `external/modp_b64` | `platform/external/modp_b64` | pdk |  |
| `external/moshi` | `platform/external/moshi` | pdk |  |
| `external/mp4parser` | `platform/external/mp4parser` | pdk |  |
| `external/mpdecimal` | `platform/external/mpdecimal` | pdk |  |
| `external/ms-tpm-20-ref` | `platform/external/ms-tpm-20-ref` | pdk |  |
| `external/mtools` | `platform/external/mtools` | pdk |  |
| `external/musl` | `platform/external/musl` | pdk |  |
| `external/nanohttpd` | `platform/external/nanohttpd` | pdk |  |
| `external/nanopb-c` | `platform/external/nanopb-c` | pdk |  |
| `external/naver-fonts` | `platform/external/naver-fonts` | pdk |  |
| `external/neon_2_sse` | `platform/external/neon_2_sse` | pdk |  |
| `external/neven` | `platform/external/neven` | pdk |  |
| `external/newfs_msdos` | `platform/external/newfs_msdos` | pdk |  |
| `external/nist-pkits` | `platform/external/nist-pkits` | pdk |  |
| `external/nist-sip` | `platform/external/nist-sip` | pdk |  |
| `external/nos/host/generic` | `platform/external/nos/host/generic` | pdk |  |
| `external/noto-fonts` | `platform/external/noto-fonts` | pdk |  |
| `external/nullaway` | `platform/external/nullaway` | pdk |  |
| `external/oauth` | `platform/external/oauth` | pdk |  |
| `external/obex` | `platform/external/obex` | pdk |  |
| `external/objenesis` | `platform/external/objenesis` | pdk |  |
| `external/oboe` | `platform/external/oboe` | pdk |  |
| `external/obstack` | `platform/external/obstack` | pdk |  |
| `external/oj-libjdwp` | `platform/external/oj-libjdwp` | pdk |  |
| `external/okhttp` | `platform/external/okhttp` | pdk |  |
| `external/okio` | `platform/external/okio` | pdk |  |
| `external/one-true-awk` | `platform/external/one-true-awk` | pdk |  |
| `external/open-dice` | `platform/external/open-dice` | pdk |  |
| `external/opencensus-java` | `platform/external/opencensus-java` | pdk,tradefed |  |
| `external/opencl-kernel-profiler` | `platform/external/opencl-kernel-profiler` | pdk |  |
| `external/opencl/llvm-project` | `platform/external/opencl/llvm-project` | pdk |  |
| `external/opentelemetry-java` | `platform/external/opentelemetry-java` | pdk |  |
| `external/opentelemetry-semconv` | `platform/external/opentelemetry-semconv` | pdk |  |
| `external/openthread` | `platform/external/openthread` | pdk |  |
| `external/openwrt-prebuilts` | `platform/external/openwrt-prebuilts` | pdk | depth=1 |
| `external/openxr-sdk` | `platform/external/openxr-sdk` | pdk |  |
| `external/opus-experimental` | `platform/external/opus-experimental` | pdk |  |
| `external/ot-br-posix` | `platform/external/ot-br-posix` | pdk |  |
| `external/ow2-asm` | `platform/external/ow2-asm` | pdk |  |
| `external/owasp/java-encoder` | `platform/external/owasp/java-encoder` | pdk |  |
| `external/owasp/sanitizer` | `platform/external/owasp/sanitizer` | pdk |  |
| `external/pandora/mmi2grpc` | `platform/external/pandora/mmi2grpc` | pdk |  |
| `external/parameter-framework` | `platform/external/parameter-framework` | pdk |  |
| `external/pciutils` | `platform/external/pciutils` | pdk |  |
| `external/pcollections` | `platform/external/pcollections` | pdk |  |
| `external/pcre` | `platform/external/pcre` | pdk |  |
| `external/pdfium` | `platform/external/pdfium` | pdk |  |
| `external/perfetto` | `platform/external/perfetto` | pdk,sysui-studio |  |
| `external/perfmark` | `platform/external/perfmark` | pdk |  |
| `external/pffft` | `platform/external/pffft` | pdk |  |
| `external/piex` | `platform/external/piex` | pdk |  |
| `external/pigweed` | `platform/external/pigweed` | pdk |  |
| `external/pixman` | `platform/external/pixman` | pdk |  |
| `external/ply` | `platform/external/ply` | pdk |  |
| `external/pogreb` | `platform/external/pogreb` | pdk |  |
| `external/private-join-and-compute` | `platform/external/private-join-and-compute` | pdk |  |
| `external/protobuf` | `platform/external/protobuf` | pdk,sysui-studio |  |
| `external/pthreadpool` | `platform/external/pthreadpool` | pdk |  |
| `external/puffin` | `platform/external/puffin` | pdk |  |
| `external/python/absl-py` | `platform/external/python/absl-py` | pdk |  |
| `external/python/apitools` | `platform/external/python/apitools` | pdk |  |
| `external/python/asn1crypto` | `platform/external/python/asn1crypto` | pdk |  |
| `external/python/bumble` | `platform/external/python/bumble` | pdk |  |
| `external/python/cachetools` | `platform/external/python/cachetools` | pdk |  |
| `external/python/cpplint` | `platform/external/python/cpplint` | pdk |  |
| `external/python/cpython3` | `platform/external/python/cpython3` | pdk |  |
| `external/python/dateutil` | `platform/external/python/dateutil` | pdk |  |
| `external/python/enum34` | `platform/external/python/enum34` | vts,pdk |  |
| `external/python/fdt` | `platform/external/python/fdt` | vts,pdk |  |
| `external/python/google-api-python-client` | `platform/external/python/google-api-python-client` | vts,pdk |  |
| `external/python/google-auth-library-python` | `platform/external/python/google-auth-library-python` | pdk |  |
| `external/python/httplib2` | `platform/external/python/httplib2` | vts,pdk |  |
| `external/python/ipaddress` | `platform/external/python/ipaddress` | pdk |  |
| `external/python/jinja` | `platform/external/python/jinja` | pdk |  |
| `external/python/mako` | `platform/external/python/mako` | pdk |  |
| `external/python/markupsafe` | `platform/external/python/markupsafe` | pdk |  |
| `external/python/mobly` | `platform/external/python/mobly` | pdk |  |
| `external/python/mypy` | `platform/external/python/mypy` | pdk |  |
| `external/python/mypy-extensions` | `platform/external/python/mypy-extensions` | pdk |  |
| `external/python/oauth2client` | `platform/external/python/oauth2client` | vts,pdk |  |
| `external/python/parse_type` | `platform/external/python/parse_type` | vts,pdk |  |
| `external/python/pathspec` | `platform/external/python/pathspec` | pdk |  |
| `external/python/pexpect` | `platform/external/python/pexpect` | pdk |  |
| `external/python/pillow` | `platform/external/python/pillow` | pdk |  |
| `external/python/portpicker` | `platform/external/python/portpicker` | pdk |  |
| `external/python/ptyprocess` | `platform/external/python/ptyprocess` | pdk |  |
| `external/python/pyasn1` | `platform/external/python/pyasn1` | vts,pdk |  |
| `external/python/pyasn1-modules` | `platform/external/python/pyasn1-modules` | vts,pdk |  |
| `external/python/pyee` | `platform/external/python/pyee` | pdk |  |
| `external/python/pyfakefs` | `platform/external/python/pyfakefs` | pdk |  |
| `external/python/pyserial` | `platform/external/python/pyserial` | pdk |  |
| `external/python/python-api-core` | `platform/external/python/python-api-core` | pdk |  |
| `external/python/pyyaml` | `platform/external/python/pyyaml` | pdk |  |
| `external/python/rsa` | `platform/external/python/rsa` | vts,pdk |  |
| `external/python/six` | `platform/external/python/six` | vts,pdk |  |
| `external/python/snippet-uiautomator` | `platform/external/python/snippet-uiautomator` | pdk |  |
| `external/python/timeout-decorator` | `platform/external/python/timeout-decorator` | pdk |  |
| `external/python/typing` | `platform/external/python/typing` | pdk |  |
| `external/python/typing_extensions` | `platform/external/python/typing_extensions` | pdk |  |
| `external/python/uritemplates` | `platform/external/python/uritemplates` | vts,pdk |  |
| `external/python/watchdog` | `platform/external/python/watchdog` | pdk |  |
| `external/qdl` | `platform/external/qdl` | pdk |  |
| `external/qpdf` | `platform/external/qpdf` | pdk |  |
| `external/rappor` | `platform/external/rappor` | pdk |  |
| `external/regex-re2` | `platform/external/regex-re2` | pdk |  |
| `external/replicaisland` | `platform/external/replicaisland` | pdk |  |
| `external/rmi4utils` | `platform/external/rmi4utils` | pdk |  |
| `external/rnnoise` | `platform/external/rnnoise` | pdk |  |
| `external/robolectric` | `platform/external/robolectric` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `external/roboto-flex-fonts` | `platform/external/roboto-flex-fonts` | pdk |  |
| `external/roboto-fonts` | `platform/external/roboto-fonts` | pdk |  |
| `external/roboto-mono` | `platform/external/roboto-mono` | pdk |  |
| `external/rootdev` | `platform/external/rootdev` | pdk |  |
| `external/rust/android-crates-io` | `platform/external/rust/android-crates-io` | pdk |  |
| `external/rust/autocxx` | `platform/external/rust/autocxx` | pdk |  |
| `external/rust/beto-rust` | `platform/external/rust/beto-rust` | pdk |  |
| `external/rust/crabbyavif` | `platform/external/rust/crabbyavif` | pdk |  |
| `external/rust/crates/openssl` | `platform/external/rust/crates/openssl` | pdk |  |
| `external/rust/crates/v4l2r` | `platform/external/rust/crates/v4l2r` | pdk |  |
| `external/rust/cros-libva` | `platform/external/rust/cros-libva` | pdk |  |
| `external/rust/cxx` | `platform/external/rust/cxx` | pdk |  |
| `external/rust/ninja-to-soong` | `platform/external/rust/ninja-to-soong` | pdk |  |
| `external/rust/pica` | `platform/external/rust/pica` | pdk |  |
| `external/rust/rutabaga_gfx` | `platform/external/rust/rutabaga_gfx` | pdk |  |
| `external/ruy` | `platform/external/ruy` | pdk |  |
| `external/s2-geometry-library-java` | `platform/external/s2-geometry-library-java` | pdk |  |
| `external/sandboxed-api` | `platform/external/sandboxed-api` | pdk |  |
| `external/scapy` | `platform/external/scapy` | pdk-fs,pdk-cw-tvc |  |
| `external/scrypt` | `platform/external/scrypt` | pdk |  |
| `external/scudo` | `platform/external/scudo` | pdk |  |
| `external/sdk-platform-java` | `platform/external/sdk-platform-java` | pdk,tradefed |  |
| `external/sdv/vsomeip` | `platform/external/sdv/vsomeip` | pdk |  |
| `external/seccomp-tests` | `platform/external/seccomp-tests` | pdk |  |
| `external/selenium` | `platform/external/selenium` | pdk |  |
| `external/selinux` | `platform/external/selinux` | pdk |  |
| `external/setfilters` | `platform/external/setfilters` | pdk |  |
| `external/setupcompat` | `platform/external/setupcompat` | pdk,sysui-studio |  |
| `external/setupdesign` | `platform/external/setupdesign` | pdk,sysui-studio |  |
| `external/sg3_utils` | `platform/external/sg3_utils` | pdk |  |
| `external/shaderc/spirv-headers` | `platform/external/shaderc/spirv-headers` | pdk |  |
| `external/shflags` | `platform/external/shflags` | pdk |  |
| `external/skia` | `platform/external/skia` | pdk,qcom_msm8x26 |  |
| `external/sl4a` | `platform/external/sl4a` | pdk |  |
| `external/slf4j` | `platform/external/slf4j` | pdk |  |
| `external/smack` | `platform/external/smack` | pdk |  |
| `external/snakeyaml` | `platform/external/snakeyaml` | pdk |  |
| `external/sonic` | `platform/external/sonic` | pdk |  |
| `external/sonivox` | `platform/external/sonivox` | pdk |  |
| `external/spdx-tools` | `platform/external/spdx-tools` | pdk |  |
| `external/speex` | `platform/external/speex` | pdk |  |
| `external/sqlite` | `platform/external/sqlite` | pdk |  |
| `external/squashfs-tools` | `platform/external/squashfs-tools` | pdk |  |
| `external/starlark-go` | `platform/external/starlark-go` | pdk |  |
| `external/stg` | `platform/external/stg` | pdk |  |
| `external/strace` | `platform/external/strace` | pdk |  |
| `external/stressapptest` | `platform/external/stressapptest` | pdk |  |
| `external/subsampling-scale-image-view` | `platform/external/subsampling-scale-image-view` | pdk | depth=1 |
| `external/swiftshader` | `platform/external/swiftshader` | pdk |  |
| `external/tagsoup` | `platform/external/tagsoup` | pdk |  |
| `external/tcpdump` | `platform/external/tcpdump` | pdk |  |
| `external/tensorflow` | `platform/external/tensorflow` | pdk |  |
| `external/testng` | `platform/external/testng` | pdk |  |
| `external/tflite-support` | `platform/external/tflite-support` | pdk |  |
| `external/threetenbp` | `platform/external/threetenbp` | pdk,tradefed |  |
| `external/timezone-boundary-builder` | `platform/external/timezone-boundary-builder` | pdk | depth=2 |
| `external/tink` | `platform/external/tink` | pdk |  |
| `external/tink-java` | `platform/external/tink-java` | pdk |  |
| `external/tinyalsa` | `platform/external/tinyalsa` | pdk |  |
| `external/tinyalsa_new` | `platform/external/tinyalsa_new` | pdk |  |
| `external/tinycompress` | `platform/external/tinycompress` | pdk |  |
| `external/tinyxml2` | `platform/external/tinyxml2` | pdk |  |
| `external/toolchain-utils` | `platform/external/toolchain-utils` | pdk-arsp-ag-sot,pdk-arsp-common |  |
| `external/toybox` | `platform/external/toybox` | pdk |  |
| `external/tpm2-tss` | `platform/external/tpm2-tss` | pdk |  |
| `external/trace-cmd` | `platform/external/trace-cmd` | pdk |  |
| `external/tremolo` | `platform/external/tremolo` | pdk |  |
| `external/trusty/arm-trusted-firmware` | `trusty/external/trusted-firmware-a` | trusty,pdk |  |
| `external/trusty/bootloader` | `trusty/external/trusty` | trusty,pdk |  |
| `external/trusty/headers` | `trusty/external/headers` | trusty,pdk |  |
| `external/trusty/lk` | `trusty/lk/common` | trusty,pdk |  |
| `external/trusty/musl` | `trusty/external/musl` | trusty,pdk |  |
| `external/truth` | `platform/external/truth` | pdk |  |
| `external/turbine` | `platform/external/turbine` | pdk |  |
| `external/ublksrv` | `platform/external/ublksrv` | pdk |  |
| `external/unicode` | `platform/external/unicode` | pdk |  |
| `external/usb-ids` | `platform/external/usb-ids` | pdk |  |
| `external/uwb` | `platform/external/uwb` | pdk |  |
| `external/v4l-utils` | `platform/external/v4l-utils` | pdk |  |
| `external/v4l2_codec2` | `platform/external/v4l2_codec2` | pdk |  |
| `external/vboot_reference` | `platform/external/vboot_reference` | pdk |  |
| `external/virtio-media` | `platform/external/virtio-media` | pdk |  |
| `external/vixl` | `platform/external/vixl` | pdk |  |
| `external/vkoverhead` | `platform/external/vkoverhead` | pdk |  |
| `external/vogar` | `platform/external/vogar` | pdk |  |
| `external/volley` | `platform/external/volley` | pdk |  |
| `external/vulkan-headers` | `platform/external/vulkan-headers` | pdk |  |
| `external/vulkan-profiles` | `platform/external/vulkan-profiles` | pdk |  |
| `external/vulkan-shader-profiler` | `platform/external/vulkan-shader-profiler` | pdk |  |
| `external/vulkan-utility-libraries` | `platform/external/vulkan-utility-libraries` | pdk |  |
| `external/vulkan-validation-layers` | `platform/external/vulkan-validation-layers` | pdk |  |
| `external/walt` | `platform/external/walt` | pdk |  |
| `external/wayland` | `platform/external/wayland` | pdk |  |
| `external/wayland-protocols` | `platform/external/wayland-protocols` | pdk |  |
| `external/webp` | `platform/external/webp` | pdk,qcom_msm8x26 |  |
| `external/webrtc` | `platform/external/webrtc` | pdk |  |
| `external/wireless-regdb` | `platform/external/wireless-regdb` | pdk |  |
| `external/wmediumd` | `platform/external/wmediumd` | pdk |  |
| `external/wpa_supplicant_8` | `platform/external/wpa_supplicant_8` | pdk |  |
| `external/wuffs-mirror-release-c` | `platform/external/wuffs-mirror-release-c` | pdk,qcom_msm8x26 |  |
| `external/wycheproof` | `platform/external/wycheproof` | pdk |  |
| `external/xmp_toolkit` | `platform/external/xmp_toolkit` | pdk |  |
| `external/xz-embedded` | `platform/external/xz-embedded` | pdk |  |
| `external/xz-java` | `platform/external/xz-java` | pdk |  |
| `external/yapf` | `platform/external/yapf` | vts,projectarch,pdk |  |
| `external/zlib` | `platform/external/zlib` | pdk |  |
| `external/zopfli` | `platform/external/zopfli` | pdk |  |
| `external/zstd` | `platform/external/zstd` | pdk |  |
| `external/zucchini` | `platform/external/zucchini` | pdk |  |
| `external/zxing` | `platform/external/zxing` | pdk |  |
| `frameworks/av` | `platform/frameworks/av` | pdk,sysui-studio |  |
| `frameworks/base` | `platform/frameworks/base` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `frameworks/compile/libbcc` | `platform/frameworks/compile/libbcc` | pdk |  |
| `frameworks/compile/mclinker` | `platform/frameworks/compile/mclinker` | pdk |  |
| `frameworks/compile/slang` | `platform/frameworks/compile/slang` | pdk |  |
| `frameworks/ex` | `platform/frameworks/ex` | pdk-cw-fs,pdk-fs |  |
| `frameworks/hardware/interfaces` | `platform/frameworks/hardware/interfaces` | pdk,sysui-studio |  |
| `frameworks/layoutlib` | `platform/frameworks/layoutlib` | pdk-cw-fs,pdk-fs |  |
| `frameworks/libs/binary_translation` | `platform/frameworks/libs/binary_translation` | pdk |  |
| `frameworks/libs/gsma_services` | `platform/frameworks/libs/gsma_services` | pdk |  |
| `frameworks/libs/modules-utils` | `platform/frameworks/libs/modules-utils` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `frameworks/libs/native_bridge_support` | `platform/frameworks/libs/native_bridge_support` | pdk |  |
| `frameworks/libs/service_entitlement` | `platform/frameworks/libs/service_entitlement` | pdk |  |
| `frameworks/libs/systemui` | `platform/frameworks/libs/systemui` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `frameworks/minikin` | `platform/frameworks/minikin` | pdk-cw-fs,pdk-fs |  |
| `frameworks/multidex` | `platform/frameworks/multidex` | pdk-cw-fs,pdk-fs |  |
| `frameworks/native` | `platform/frameworks/native` | pdk,sysui-studio |  |
| `frameworks/opt/bitmap` | `platform/frameworks/opt/bitmap` | pdk-fs |  |
| `frameworks/opt/calendar` | `platform/frameworks/opt/calendar` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/car/services` | `platform/frameworks/opt/car/services` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/car/setupwizard` | `platform/frameworks/opt/car/setupwizard` | pdk |  |
| `frameworks/opt/chips` | `platform/frameworks/opt/chips` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/colorpicker` | `platform/frameworks/opt/colorpicker` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/localepicker` | `platform/frameworks/opt/localepicker` | pdk-arsp-ag-sot,pdk-arsp-common |  |
| `frameworks/opt/net/ims` | `platform/frameworks/opt/net/ims` | frameworks_ims,pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/net/voip` | `platform/frameworks/opt/net/voip` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/net/wifi` | `platform/frameworks/opt/net/wifi` | pdk,sysui-studio |  |
| `frameworks/opt/photoviewer` | `platform/frameworks/opt/photoviewer` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/setupwizard` | `platform/frameworks/opt/setupwizard` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/telephony` | `platform/frameworks/opt/telephony` | pdk,sysui-studio |  |
| `frameworks/opt/timezonepicker` | `platform/frameworks/opt/timezonepicker` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/tv/tvsystem` | `platform/frameworks/opt/tv/tvsystem` | pdk-cw-fs,pdk-fs |  |
| `frameworks/opt/vcard` | `platform/frameworks/opt/vcard` | pdk-cw-fs,pdk-fs |  |
| `frameworks/proto_logging` | `platform/frameworks/proto_logging` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `frameworks/rs` | `platform/frameworks/rs` | pdk |  |
| `frameworks/wilhelm` | `platform/frameworks/wilhelm` | pdk-cw-fs,pdk-fs |  |
| `hardware/broadcom/libbt` | `platform/hardware/broadcom/libbt` | pdk |  |
| `hardware/broadcom/wlan` | `platform/hardware/broadcom/wlan` | pdk,broadcom_wlan |  |
| `hardware/google/apf` | `platform/hardware/google/apf` | pdk |  |
| `hardware/google/av` | `platform/hardware/google/av` | pdk |  |
| `hardware/google/camera` | `platform/hardware/google/camera` | pdk |  |
| `hardware/google/gfxstream` | `platform/hardware/google/gfxstream` | pdk |  |
| `hardware/google/interfaces` | `platform/hardware/google/interfaces` | pdk,sysui-studio |  |
| `hardware/interfaces` | `platform/hardware/interfaces` | pdk,sysui-studio |  |
| `hardware/invensense` | `platform/hardware/invensense` | invensense,pdk |  |
| `hardware/libhardware` | `platform/hardware/libhardware` | pdk |  |
| `hardware/libhardware_legacy` | `platform/hardware/libhardware_legacy` | pdk |  |
| `hardware/nxp/keymint` | `platform/hardware/nxp/keymint` | pdk |  |
| `hardware/nxp/nfc` | `platform/hardware/nxp/nfc` | pdk |  |
| `hardware/nxp/nxp_mcu_loader` | `platform/hardware/nxp/nxp_mcu_loader` | pdk |  |
| `hardware/nxp/secure_element` | `platform/hardware/nxp/secure_element` | pdk |  |
| `hardware/nxp/uwb` | `platform/hardware/nxp/uwb` | pdk-arsp-ag-sot,pdk-arsp-common |  |
| `hardware/nxp/weaver` | `platform/hardware/nxp/weaver` | pdk |  |
| `hardware/qcom/wlan` | `platform/hardware/qcom/wlan` | qcom_wlan,pdk-qcom |  |
| `hardware/ril` | `platform/hardware/ril` | pdk |  |
| `hardware/samsung/nfc` | `platform/hardware/samsung/nfc` | pdk |  |
| `hardware/sdv/interfaces` | `platform/hardware/sdv/interfaces` | swcar,pdk |  |
| `hardware/st/nfc` | `platform/hardware/st/nfc` | pdk |  |
| `hardware/st/secure_element` | `platform/hardware/st/secure_element` | pdk |  |
| `hardware/st/secure_element2` | `platform/hardware/st/secure_element2` | pdk |  |
| `hardware/synaptics/wlan` | `platform/hardware/synaptics/wlan` | pdk |  |
| `hardware/telink/atv/refDesignRcu` | `platform/hardware/telink/atv/refDesignRcu` | pdk |  |
| `hardware/ti/am57x` | `platform/hardware/ti/am57x` | pdk |  |
| `kernel/configs` | `kernel/configs` | vts,pdk |  |
| `kernel/prebuilts/6.1/arm64` | `kernel/prebuilts/6.1/arm64` | pdk | depth=1 |
| `kernel/prebuilts/6.1/x86_64` | `kernel/prebuilts/6.1/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/6.12/arm64` | `kernel/prebuilts/6.12/arm64` | pdk | depth=1 |
| `kernel/prebuilts/6.12/x86_64` | `kernel/prebuilts/6.12/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/6.18/arm64` | `kernel/prebuilts/6.18/arm64` | pdk | depth=1 |
| `kernel/prebuilts/6.18/x86_64` | `kernel/prebuilts/6.18/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/6.6/arm64` | `kernel/prebuilts/6.6/arm64` | pdk | depth=1 |
| `kernel/prebuilts/6.6/x86_64` | `kernel/prebuilts/6.6/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/trusty/6.12/arm64` | `kernel/prebuilts/common-modules/trusty/6.12/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/trusty/6.18/arm64` | `kernel/prebuilts/common-modules/trusty/6.18/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/trusty/6.6/arm64` | `kernel/prebuilts/common-modules/trusty/6.6/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.1/arm64` | `kernel/prebuilts/common-modules/virtual-device/6.1/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.1/x86-64` | `kernel/prebuilts/common-modules/virtual-device/6.1/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.12/arm64` | `kernel/prebuilts/common-modules/virtual-device/6.12/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.12/x86-64` | `kernel/prebuilts/common-modules/virtual-device/6.12/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.18/arm64` | `kernel/prebuilts/common-modules/virtual-device/6.18/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.18/x86-64` | `kernel/prebuilts/common-modules/virtual-device/6.18/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.6/arm64` | `kernel/prebuilts/common-modules/virtual-device/6.6/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/6.6/x86-64` | `kernel/prebuilts/common-modules/virtual-device/6.6/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/mainline/arm64` | `kernel/prebuilts/common-modules/virtual-device/mainline/arm64` | pdk | depth=1 |
| `kernel/prebuilts/common-modules/virtual-device/mainline/x86-64` | `kernel/prebuilts/common-modules/virtual-device/mainline/x86-64` | pdk | depth=1 |
| `kernel/prebuilts/mainline/arm64` | `kernel/prebuilts/mainline/arm64` | pdk | depth=1 |
| `kernel/prebuilts/mainline/x86_64` | `kernel/prebuilts/mainline/x86-64` | pdk | depth=1 |
| `kernel/tests` | `kernel/tests` | vts,pdk |  |
| `libcore` | `platform/libcore` | pdk,sysui-studio |  |
| `libnativehelper` | `platform/libnativehelper` | pdk |  |
| `packages/apps/AvatarPicker` | `platform/packages/apps/AvatarPicker` | pdk-fs |  |
| `packages/apps/BasicSmsReceiver` | `platform/packages/apps/BasicSmsReceiver` | pdk-cw-fs,pdk-fs |  |
| `packages/apps/Browser2` | `platform/packages/apps/Browser2` | pdk-fs |  |
| `packages/apps/Calendar` | `platform/packages/apps/Calendar` | pdk-fs |  |
| `packages/apps/Camera2` | `platform/packages/apps/Camera2` | pdk-fs |  |
| `packages/apps/Car/CalendarPrebuilt` | `platform/packages/apps/Car/CalendarPrebuilt` | pdk-fs |  |
| `packages/apps/Car/Cluster` | `platform/packages/apps/Car/Cluster` | pdk-fs |  |
| `packages/apps/Car/DataSubscriptionReference` | `platform/packages/apps/Car/DataSubscriptionReference` | pdk-fs |  |
| `packages/apps/Car/DebuggingRestrictionController` | `platform/packages/apps/Car/DebuggingRestrictionController` | pdk-fs |  |
| `packages/apps/Car/DialerPrebuilt` | `platform/packages/apps/Car/DialerPrebuilt` | pdk-fs |  |
| `packages/apps/Car/DriverUIPrebuilt` | `platform/packages/apps/Car/DriverUIPrebuilt` | pdk-fs |  |
| `packages/apps/Car/LatinIME` | `platform/packages/apps/Car/LatinIME` | pdk-fs |  |
| `packages/apps/Car/Launcher` | `platform/packages/apps/Car/Launcher` | pdk-fs |  |
| `packages/apps/Car/LinkViewer` | `platform/packages/apps/Car/LinkViewer` | pdk-fs |  |
| `packages/apps/Car/LocalMediaPlayer` | `platform/packages/apps/Car/LocalMediaPlayer` | pdk-fs |  |
| `packages/apps/Car/MediaPrebuilt` | `platform/packages/apps/Car/MediaPrebuilt` | pdk-fs |  |
| `packages/apps/Car/MessengerPrebuilt` | `platform/packages/apps/Car/MessengerPrebuilt` | pdk-fs |  |
| `packages/apps/Car/Notification` | `platform/packages/apps/Car/Notification` | pdk-fs |  |
| `packages/apps/Car/Provision` | `platform/packages/apps/Car/Provision` | pdk-fs |  |
| `packages/apps/Car/RadioPrebuilt` | `platform/packages/apps/Car/RadioPrebuilt` | pdk-fs |  |
| `packages/apps/Car/References` | `platform/packages/apps/Car/References` | pdk-fs |  |
| `packages/apps/Car/RotaryController` | `platform/packages/apps/Car/RotaryController` | pdk-fs,pdk-cw-tvc |  |
| `packages/apps/Car/RotaryImePrebuilt` | `platform/packages/apps/Car/RotaryImePrebuilt` | pdk-fs |  |
| `packages/apps/Car/Settings` | `platform/packages/apps/Car/Settings` | pdk-fs,pdk-cw-tvc |  |
| `packages/apps/Car/SettingsIntelligence` | `platform/packages/apps/Car/SettingsIntelligence` | pdk-fs |  |
| `packages/apps/Car/SystemUI` | `platform/packages/apps/Car/SystemUI` | pdk-fs,pdk-cw-tvc |  |
| `packages/apps/Car/SystemUpdater` | `platform/packages/apps/Car/SystemUpdater` | pdk-fs |  |
| `packages/apps/Car/Templates` | `platform/packages/apps/Car/Templates` | pdk-fs |  |
| `packages/apps/Car/TemplatesPrebuilt` | `platform/packages/apps/Car/TemplatesPrebuilt` | pdk-fs |  |
| `packages/apps/Car/VoiceControl` | `platform/packages/apps/Car/VoiceControl` | pdk-fs |  |
| `packages/apps/Car/systemlibs` | `platform/packages/apps/Car/systemlibs` | pdk-fs,pdk-cw-tvc |  |
| `packages/apps/CarrierConfig` | `platform/packages/apps/CarrierConfig` | pdk-cw-fs,pdk-fs |  |
| `packages/apps/CellBroadcastReceiver` | `platform/packages/apps/CellBroadcastReceiver` | pdk-cw-fs,pdk-fs |  |
| `packages/apps/CertInstaller` | `platform/packages/apps/CertInstaller` | pdk-cw-fs,pdk-fs |  |
| `packages/apps/Contacts` | `platform/packages/apps/Contacts` | pdk-fs |  |
| `packages/apps/ContactsPicker` | `platform/packages/apps/ContactsPicker` | pdk-fs |  |
| `packages/apps/DeskClock` | `platform/packages/apps/DeskClock` | pdk-fs |  |
| `packages/apps/DevCamera` | `platform/packages/apps/DevCamera` | pdk |  |
| `packages/apps/DeviceDiagnostics` | `platform/packages/apps/DeviceDiagnostics` | pdk |  |
| `packages/apps/Dialer` | `platform/packages/apps/Dialer` | pdk-fs |  |
| `packages/apps/DocumentsUI` | `platform/packages/apps/DocumentsUI` | pdk-cw-fs,pdk-fs |  |
| `packages/apps/EmergencyInfo` | `platform/packages/apps/EmergencyInfo` | pdk-fs |  |
| `packages/apps/EyeDropper` | `platform/packages/apps/EyeDropper` | pdk-fs |  |
| `packages/apps/Gallery` | `platform/packages/apps/Gallery` | pdk-fs |  |
| `packages/apps/Gallery2` | `platform/packages/apps/Gallery2` | pdk-fs |  |
| `packages/apps/HTMLViewer` | `platform/packages/apps/HTMLViewer` | pdk-fs |  |
| `packages/apps/ImsServiceEntitlement` | `platform/packages/apps/ImsServiceEntitlement` | pdk-fs |  |
| `packages/apps/KeyChain` | `platform/packages/apps/KeyChain` | pdk-fs |  |
| `packages/apps/Launcher3` | `platform/packages/apps/Launcher3` | pdk-fs,sysui-studio,pdk-cw-tvc |  |
| `packages/apps/Login` | `platform/packages/apps/Login` | pdk-fs |  |
| `packages/apps/ManagedProvisioning` | `platform/packages/apps/ManagedProvisioning` | pdk-fs |  |
| `packages/apps/Messaging` | `platform/packages/apps/Messaging` | pdk-fs |  |
| `packages/apps/Multiuser` | `platform/packages/apps/Multiuser` | pdk-fs |  |
| `packages/apps/Music` | `platform/packages/apps/Music` | pdk-fs |  |
| `packages/apps/MusicFX` | `platform/packages/apps/MusicFX` | pdk-fs |  |
| `packages/apps/OnDeviceAppPrediction` | `platform/packages/apps/OnDeviceAppPrediction` | pdk-fs |  |
| `packages/apps/PersonalContext` | `platform/packages/apps/PersonalContext` | pdk-fs,sysui-studio |  |
| `packages/apps/PhoneCommon` | `platform/packages/apps/PhoneCommon` | pdk-cw-fs,pdk-fs |  |
| `packages/apps/PrivateSpace` | `platform/packages/apps/PrivateSpace` | pdk-fs |  |
| `packages/apps/Protips` | `platform/packages/apps/Protips` | pdk-fs |  |
| `packages/apps/Provision` | `platform/packages/apps/Provision` | pdk-fs |  |
| `packages/apps/QuickAccessWallet` | `platform/packages/apps/QuickAccessWallet` | pdk-fs |  |
| `packages/apps/QuickSearchBox` | `platform/packages/apps/QuickSearchBox` | pdk-fs |  |
| `packages/apps/SafetyRegulatoryInfo` | `platform/packages/apps/SafetyRegulatoryInfo` | pdk-fs |  |
| `packages/apps/SampleLocationAttribution` | `platform/packages/apps/SampleLocationAttribution` | pdk-fs |  |
| `packages/apps/SecureElement` | `platform/packages/apps/SecureElement` | apps_se,pdk-fs,pdk-cw-fs |  |
| `packages/apps/Settings` | `platform/packages/apps/Settings` | pdk-fs,pdk-cw-tvc,sysui-studio |  |
| `packages/apps/SettingsIntelligence` | `platform/packages/apps/SettingsIntelligence` | pdk-fs |  |
| `packages/apps/SpareParts` | `platform/packages/apps/SpareParts` | pdk-fs |  |
| `packages/apps/Stk` | `platform/packages/apps/Stk` | apps_stk,pdk-fs |  |
| `packages/apps/StorageManager` | `platform/packages/apps/StorageManager` | pdk-fs |  |
| `packages/apps/SystemUIAuxiliary` | `platform/packages/apps/SystemUIAuxiliary` | pdk-fs,sysui-studio |  |
| `packages/apps/SystemUIGo` | `platform/packages/apps/SystemUIGo` | pdk-fs |  |
| `packages/apps/TV` | `platform/packages/apps/TV` | pdk |  |
| `packages/apps/Tag` | `platform/packages/apps/Tag` | pdk-fs |  |
| `packages/apps/Test/connectivity` | `platform/packages/apps/Test/connectivity` | pdk |  |
| `packages/apps/ThemePicker` | `platform/packages/apps/ThemePicker` | pdk-fs,sysui-studio |  |
| `packages/apps/Traceur` | `platform/packages/apps/Traceur` | pdk-fs,sysui-studio,pdk-cw-tvc |  |
| `packages/apps/TvFeedbackConsent` | `platform/packages/apps/TvFeedbackConsent` | pdk-fs |  |
| `packages/apps/TvSettings` | `platform/packages/apps/TvSettings` | pdk-fs,pdk-cw-tvc |  |
| `packages/apps/TvSystemUI` | `platform/packages/apps/TvSystemUI` | pdk-fs |  |
| `packages/apps/UniversalMediaPlayer` | `platform/packages/apps/UniversalMediaPlayer` |  |  |
| `packages/apps/VirtualGamepad` | `platform/packages/apps/VirtualGamepad` | pdk-fs |  |
| `packages/apps/WallpaperPicker2` | `platform/packages/apps/WallpaperPicker2` | pdk-fs,sysui-studio |  |
| `packages/inputmethods/LatinIME` | `platform/packages/inputmethods/LatinIME` | pdk-fs |  |
| `packages/inputmethods/LeanbackIME` | `platform/packages/inputmethods/LeanbackIME` | pdk-fs |  |
| `packages/modules/AdServices` | `platform/packages/modules/AdServices` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `packages/modules/AppSearch` | `platform/packages/modules/AppSearch` | pdk |  |
| `packages/modules/ArtPrebuilt` | `platform/packages/modules/ArtPrebuilt` | pdk | depth=1 |
| `packages/modules/Bluetooth` | `platform/packages/modules/Bluetooth` | pdk |  |
| `packages/modules/CaptivePortalLogin` | `platform/packages/modules/CaptivePortalLogin` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/CellBroadcastService` | `platform/packages/modules/CellBroadcastService` | pdk |  |
| `packages/modules/ConfigInfrastructure` | `platform/packages/modules/ConfigInfrastructure` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Connectivity` | `platform/packages/modules/Connectivity` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/CrashRecovery` | `platform/packages/modules/CrashRecovery` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/DeviceLock` | `platform/packages/modules/DeviceLock` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/DnsResolver` | `platform/packages/modules/DnsResolver` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/ExtServices` | `platform/packages/modules/ExtServices` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Files` | `platform/packages/modules/Files` | pdk-fs |  |
| `packages/modules/GenericBootstrappingArchitecture` | `platform/packages/modules/GenericBootstrappingArchitecture` | pdk |  |
| `packages/modules/GeoTZ` | `platform/packages/modules/GeoTZ` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Gki` | `platform/packages/modules/Gki` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Graphics` | `platform/packages/modules/Graphics` | pdk-fs |  |
| `packages/modules/HealthFitness` | `platform/packages/modules/HealthFitness` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/IPsec` | `platform/packages/modules/IPsec` | pdk |  |
| `packages/modules/ImsMedia` | `platform/packages/modules/ImsMedia` | pdk |  |
| `packages/modules/ImsStack` | `platform/packages/modules/ImsStack` | pdk |  |
| `packages/modules/IntentResolver` | `platform/packages/modules/IntentResolver` | pdk,sysui-studio |  |
| `packages/modules/Media` | `platform/packages/modules/Media` | pdk |  |
| `packages/modules/ModuleMetadata` | `platform/packages/modules/ModuleMetadata` | pdk |  |
| `packages/modules/NetworkStack` | `platform/packages/modules/NetworkStack` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/NeuralNetworks` | `platform/packages/modules/NeuralNetworks` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Nfc` | `platform/packages/modules/Nfc` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/NpuManager` | `platform/packages/modules/NpuManager` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/OnDevicePersonalization` | `platform/packages/modules/OnDevicePersonalization` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Permission` | `platform/packages/modules/Permission` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Profiling` | `platform/packages/modules/Profiling` | pdk |  |
| `packages/modules/RemoteKeyProvisioning` | `platform/packages/modules/RemoteKeyProvisioning` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/RuntimeI18n` | `platform/packages/modules/RuntimeI18n` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Scheduling` | `platform/packages/modules/Scheduling` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/SdkExtensions` | `platform/packages/modules/SdkExtensions` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/StatsD` | `platform/packages/modules/StatsD` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Telecom` | `platform/packages/modules/Telecom` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Telephony` | `platform/packages/modules/Telephony` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/ThreadNetwork` | `platform/packages/modules/ThreadNetwork` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/UprobeStats` | `platform/packages/modules/UprobeStats` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Uwb` | `platform/packages/modules/Uwb` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/Virtualization` | `platform/packages/modules/Virtualization` | pdk |  |
| `packages/modules/WebApp` | `platform/packages/modules/WebApp` | pdk-fs,pdk-cw-tvc |  |
| `packages/modules/WebViewBootstrap` | `platform/packages/modules/WebViewBootstrap` | pdk |  |
| `packages/modules/Wifi` | `platform/packages/modules/Wifi` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `packages/modules/adb` | `platform/packages/modules/adb` | pdk |  |
| `packages/modules/common` | `platform/packages/modules/common` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/desktop/Serviceability` | `platform/packages/modules/desktop/Serviceability` | pdk-cw-fs,pdk-fs |  |
| `packages/modules/vndk` | `platform/packages/modules/vndk` | pdk-cw-fs,pdk-fs |  |
| `packages/providers/BlockedNumberProvider` | `platform/packages/providers/BlockedNumberProvider` | pdk-fs |  |
| `packages/providers/BookmarkProvider` | `platform/packages/providers/BookmarkProvider` | pdk-fs |  |
| `packages/providers/CalendarProvider` | `platform/packages/providers/CalendarProvider` | pdk-cw-fs,pdk-fs |  |
| `packages/providers/CallLogProvider` | `platform/packages/providers/CallLogProvider` | pdk-fs |  |
| `packages/providers/ContactsKeysProvider` | `platform/packages/providers/ContactsKeysProvider` | pdk-cw-fs,pdk-fs |  |
| `packages/providers/ContactsProvider` | `platform/packages/providers/ContactsProvider` | pdk-cw-fs,pdk-fs |  |
| `packages/providers/DownloadProvider` | `platform/packages/providers/DownloadProvider` | pdk-cw-fs,pdk-fs |  |
| `packages/providers/MediaProvider` | `platform/packages/providers/MediaProvider` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `packages/providers/PartnerBookmarksProvider` | `platform/packages/providers/PartnerBookmarksProvider` | pdk-fs |  |
| `packages/providers/TelephonyProvider` | `platform/packages/providers/TelephonyProvider` | pdk-cw-fs,pdk-fs |  |
| `packages/providers/TvProvider` | `platform/packages/providers/TvProvider` | pdk-fs |  |
| `packages/providers/UserDictionaryProvider` | `platform/packages/providers/UserDictionaryProvider` | pdk-cw-fs,pdk-fs |  |
| `packages/screensavers/Basic` | `platform/packages/screensavers/Basic` | pdk-fs |  |
| `packages/screensavers/PhotoTable` | `platform/packages/screensavers/PhotoTable` | pdk-fs |  |
| `packages/services/AlternativeNetworkAccess` | `platform/packages/services/AlternativeNetworkAccess` | pdk-cw-fs,pdk-fs |  |
| `packages/services/BuiltInPrintService` | `platform/packages/services/BuiltInPrintService` | pdk-cw-fs,pdk-fs |  |
| `packages/services/Car` | `platform/packages/services/Car` | pdk-cw-fs,pdk-fs |  |
| `packages/services/CrossDeviceSync` | `platform/packages/services/CrossDeviceSync` | pdk-cw-fs,pdk-fs |  |
| `packages/services/DeviceAsWebcam` | `platform/packages/services/DeviceAsWebcam` | pdk-cw-fs,pdk-fs |  |
| `packages/services/DroidfoodAttestationFixer` | `platform/packages/services/DroidfoodAttestationFixer` | pdk-cw-fs,pdk-fs |  |
| `packages/services/Iwlan` | `platform/packages/services/Iwlan` | pdk-cw-fs,pdk-fs |  |
| `packages/services/Mms` | `platform/packages/services/Mms` | pdk-cw-fs,pdk-fs |  |
| `packages/services/Mtp` | `platform/packages/services/Mtp` | pdk-cw-fs,pdk-fs |  |
| `packages/services/QualifiedNetworksService` | `platform/packages/services/QualifiedNetworksService` | pdk-cw-fs,pdk-fs |  |
| `packages/services/Telecomm` | `platform/packages/services/Telecomm` | pdk-cw-fs,pdk-fs |  |
| `packages/services/Telephony` | `platform/packages/services/Telephony` | pdk-cw-fs,pdk-fs |  |
| `packages/services/display_safety` | `platform/packages/services/display_safety` | swcar,pdk |  |
| `packages/wallpapers/LivePicker` | `platform/packages/wallpapers/LivePicker` | pdk-fs |  |
| `pdk` | `platform/pdk` | pdk |  |
| `platform_testing` | `platform/platform_testing` | pdk-fs,pdk-cw-fs,cts,sysui-studio |  |
| `prebuilts/abi-dumps/ndk` | `platform/prebuilts/abi-dumps/ndk` | pdk-cw-fs,pdk-fs | depth=1 |
| `prebuilts/abi-dumps/platform` | `platform/prebuilts/abi-dumps/platform` | pdk-cw-fs,pdk-fs | depth=1 |
| `prebuilts/abi-dumps/vndk` | `platform/prebuilts/abi-dumps/vndk` | pdk-cw-fs,pdk-fs | depth=1 |
| `prebuilts/android-emulator` | `platform/prebuilts/android-emulator` | pdk-fs | depth=1 |
| `prebuilts/asuite` | `platform/prebuilts/asuite` | pdk | depth=1 |
| `prebuilts/bazel/common` | `platform/prebuilts/bazel/common` | pdk | depth=1 |
| `prebuilts/build-tools` | `platform/prebuilts/build-tools` | pdk,sysui-studio | depth=1 |
| `prebuilts/bundletool` | `platform/prebuilts/bundletool` | pdk | depth=1 |
| `prebuilts/checkcolor` | `platform/prebuilts/checkcolor` | pdk,sysui-studio | depth=1 |
| `prebuilts/checkstyle` | `platform/prebuilts/checkstyle` | pdk,sysui-studio | depth=1 |
| `prebuilts/cipd` | `platform/prebuilts/cipd` | pdk,sysui-studio | depth=1 |
| `prebuilts/clang-tools` | `platform/prebuilts/clang-tools` | pdk | depth=1 |
| `prebuilts/clang/host/darwin-x86` | `platform/prebuilts/clang/host/darwin-x86` | notdefault,platform-darwin,pdk,darwin,sysui-studio | depth=1 |
| `prebuilts/clang/host/linux-arm64` | `platform/prebuilts/clang/host/linux-arm64` | pdk | depth=1 |
| `prebuilts/clang/host/linux-x86` | `platform/prebuilts/clang/host/linux-x86` | pdk,sysui-studio | depth=1 |
| `prebuilts/cmake/linux-x86` | `platform/prebuilts/cmake/linux-x86` | pdk | depth=1 |
| `prebuilts/cmdline-tools` | `platform/prebuilts/cmdline-tools` | pdk-cw-fs,pdk-fs,sysui-studio | depth=1 |
| `prebuilts/devtools` | `platform/prebuilts/devtools` | pdk-fs | depth=1 |
| `prebuilts/gcc/linux-x86/host/x86_64-linux-glibc2.17-4.8` | `platform/prebuilts/gcc/linux-x86/host/x86_64-linux-glibc2.17-4.8` | pdk,linux | depth=1 |
| `prebuilts/gcc/linux-x86/host/x86_64-w64-mingw32-4.8` | `platform/prebuilts/gcc/linux-x86/host/x86_64-w64-mingw32-4.8` | pdk-cw-fs,pdk-fs | depth=1 |
| `prebuilts/go/darwin-x86` | `platform/prebuilts/go/darwin-x86` | notdefault,platform-darwin,darwin,pdk,tradefed | depth=1 |
| `prebuilts/go/linux-arm64` | `platform/prebuilts/go/linux-arm64` | linux,pdk,tradefed | depth=1 |
| `prebuilts/go/linux-x86` | `platform/prebuilts/go/linux-x86` | linux,pdk,tradefed | depth=1 |
| `prebuilts/gradle-plugin` | `platform/prebuilts/gradle-plugin` | pdk,pdk-cw-fs,pdk-fs | depth=1 |
| `prebuilts/jdk/jdk21` | `platform/prebuilts/jdk/jdk21` | pdk,sysui-studio | depth=1 |
| `prebuilts/jdk/jdk25` | `platform/prebuilts/jdk/jdk25` | pdk,sysui-studio | depth=1 |
| `prebuilts/jdk/jdk8` | `platform/prebuilts/jdk/jdk8` | pdk | depth=1 |
| `prebuilts/ktlint` | `platform/prebuilts/ktlint` | pdk,sysui-studio | depth=1 |
| `prebuilts/manifest-merger` | `platform/prebuilts/manifest-merger` | pdk | depth=1 |
| `prebuilts/maven_repo/bumptech` | `platform/prebuilts/maven_repo/bumptech` | pdk-cw-fs,pdk-fs | depth=1 |
| `prebuilts/metalava` | `platform/prebuilts/metalava` | pdk,tools | depth=1 |
| `prebuilts/misc` | `platform/prebuilts/misc` | pdk,sysui-studio | depth=1 |
| `prebuilts/module_sdk/AdServices` | `platform/prebuilts/module_sdk/AdServices` | pdk-arsp-ag-sot,pdk-arsp-common | depth=1 |
| `prebuilts/module_sdk/AppSearch` | `platform/prebuilts/module_sdk/AppSearch` | pdk-arsp-ag-sot,pdk-arsp-common | depth=1 |
| `prebuilts/module_sdk/Bluetooth` | `platform/prebuilts/module_sdk/Bluetooth` |  | depth=1 |
| `prebuilts/module_sdk/ConfigInfrastructure` | `platform/prebuilts/module_sdk/ConfigInfrastructure` |  | depth=1 |
| `prebuilts/module_sdk/Connectivity` | `platform/prebuilts/module_sdk/Connectivity` |  | depth=1 |
| `prebuilts/module_sdk/CrashRecovery` | `platform/prebuilts/module_sdk/CrashRecovery` |  | depth=1 |
| `prebuilts/module_sdk/DeviceLock` | `platform/prebuilts/module_sdk/DeviceLock` | pdk-arsp-ag-sot,pdk-arsp-common | depth=1 |
| `prebuilts/module_sdk/Files` | `platform/prebuilts/module_sdk/Files` |  | depth=1 |
| `prebuilts/module_sdk/Graphics` | `platform/prebuilts/module_sdk/Graphics` |  | depth=1 |
| `prebuilts/module_sdk/HealthFitness` | `platform/prebuilts/module_sdk/HealthFitness` |  | depth=1 |
| `prebuilts/module_sdk/IPsec` | `platform/prebuilts/module_sdk/IPsec` |  | depth=1 |
| `prebuilts/module_sdk/Media` | `platform/prebuilts/module_sdk/Media` |  | depth=1 |
| `prebuilts/module_sdk/MediaProvider` | `platform/prebuilts/module_sdk/MediaProvider` |  | depth=1 |
| `prebuilts/module_sdk/Nfc` | `platform/prebuilts/module_sdk/Nfc` |  | depth=1 |
| `prebuilts/module_sdk/NpuManager` | `platform/prebuilts/module_sdk/NpuManager` |  | depth=1 |
| `prebuilts/module_sdk/OnDevicePersonalization` | `platform/prebuilts/module_sdk/OnDevicePersonalization` |  | depth=1 |
| `prebuilts/module_sdk/Permission` | `platform/prebuilts/module_sdk/Permission` | pdk-arsp-ag-sot,pdk-arsp-common | depth=1 |
| `prebuilts/module_sdk/Profiling` | `platform/prebuilts/module_sdk/Profiling` |  | depth=1 |
| `prebuilts/module_sdk/RemoteKeyProvisioning` | `platform/prebuilts/module_sdk/RemoteKeyProvisioning` |  | depth=1 |
| `prebuilts/module_sdk/Scheduling` | `platform/prebuilts/module_sdk/Scheduling` |  | depth=1 |
| `prebuilts/module_sdk/SdkExtensions` | `platform/prebuilts/module_sdk/SdkExtensions` |  | depth=1 |
| `prebuilts/module_sdk/StatsD` | `platform/prebuilts/module_sdk/StatsD` |  | depth=1 |
| `prebuilts/module_sdk/Telephony` | `platform/prebuilts/module_sdk/Telephony` |  | depth=1 |
| `prebuilts/module_sdk/UprobeStats` | `platform/prebuilts/module_sdk/UprobeStats` |  | depth=1 |
| `prebuilts/module_sdk/Uwb` | `platform/prebuilts/module_sdk/Uwb` |  | depth=1 |
| `prebuilts/module_sdk/WebApp` | `platform/prebuilts/module_sdk/WebApp` |  | depth=1 |
| `prebuilts/module_sdk/WebViewBootstrap` | `platform/prebuilts/module_sdk/WebViewBootstrap` |  | depth=1 |
| `prebuilts/module_sdk/Wifi` | `platform/prebuilts/module_sdk/Wifi` |  | depth=1 |
| `prebuilts/module_sdk/art` | `platform/prebuilts/module_sdk/art` | pdk-arsp-ag-sot,pdk-arsp-common | depth=1 |
| `prebuilts/module_sdk/conscrypt` | `platform/prebuilts/module_sdk/conscrypt` | pdk-arsp-ag-sot,pdk-arsp-common | depth=1 |
| `prebuilts/ndk` | `platform/prebuilts/ndk` | pdk | depth=1 |
| `prebuilts/qemu-kernel` | `platform/prebuilts/qemu-kernel` | pdk | depth=1 |
| `prebuilts/r8` | `platform/prebuilts/r8` | pdk,sysui-studio | depth=1 |
| `prebuilts/remoteexecution-client` | `platform/prebuilts/remoteexecution-client` | pdk | depth=1 |
| `prebuilts/runtime` | `platform/prebuilts/runtime` | pdk | depth=1 |
| `prebuilts/rust` | `platform/prebuilts/rust` | pdk | depth=1 |
| `prebuilts/rust-toolchain/darwin` | `platform/prebuilts/rust-toolchain/darwin` | notdefault,platform-darwin,darwin,pdk | depth=1 |
| `prebuilts/rust-toolchain/linux-arm64` | `platform/prebuilts/rust-toolchain/linux-arm64` | pdk | depth=1 |
| `prebuilts/rust-toolchain/linux-musl-x86` | `platform/prebuilts/rust-toolchain/linux-musl-x86` | pdk | depth=1 |
| `prebuilts/rust-toolchain/linux-x86` | `platform/prebuilts/rust-toolchain/linux-x86` | pdk | depth=1 |
| `prebuilts/sdk` | `platform/prebuilts/sdk` | pdk,sysui-studio | depth=1 |
| `prebuilts/siso` | `platform/prebuilts/siso` | pdk | depth=1 |
| `prebuilts/tools` | `platform/prebuilts/tools` | pdk,tools,sysui-studio | depth=1 |
| `prebuilts/vndk/v31` | `platform/prebuilts/vndk/v31` | pdk | depth=1 |
| `prebuilts/vndk/v32` | `platform/prebuilts/vndk/v32` | pdk | depth=1 |
| `prebuilts/vndk/v33` | `platform/prebuilts/vndk/v33` | pdk | depth=1 |
| `prebuilts/vndk/v34` | `platform/prebuilts/vndk/v34` | pdk | depth=1 |
| `sdk` | `platform/sdk` | pdk-cw-fs,pdk-fs |  |
| `system/acpi/bert_collector` | `platform/system/acpi/bert_collector` | pdk |  |
| `system/apex` | `platform/system/apex` | pdk |  |
| `system/authgraph` | `platform/system/authgraph` | pdk |  |
| `system/bpf` | `platform/system/bpf` | pdk |  |
| `system/bpfprogs` | `platform/system/bpfprogs` | pdk |  |
| `system/ca-certificates` | `platform/system/ca-certificates` | pdk |  |
| `system/chre` | `platform/system/chre` | pdk |  |
| `system/connectivity/wificond` | `platform/system/connectivity/wificond` | pdk |  |
| `system/core` | `platform/system/core` | pdk |  |
| `system/dmesgd` | `platform/system/dmesgd` | pdk |  |
| `system/extras` | `platform/system/extras` | pdk |  |
| `system/fs/casefolding_remover` | `platform/system/fs/casefolding_remover` | pdk |  |
| `system/fs/fs_mgr` | `platform/system/fs/fs_mgr` | pdk |  |
| `system/gatekeeper` | `platform/system/gatekeeper` | pdk |  |
| `system/gsid` | `platform/system/gsid` | pdk |  |
| `system/hardware/interfaces` | `platform/system/hardware/interfaces` | pdk,sysui-studio |  |
| `system/hwservicemanager` | `platform/system/hwservicemanager` | pdk |  |
| `system/incremental_delivery` | `platform/system/incremental_delivery` | pdk |  |
| `system/keymaster` | `platform/system/keymaster` | pdk |  |
| `system/keymint` | `platform/system/keymint` | pdk |  |
| `system/lfi` | `platform/system/lfi` | pdk |  |
| `system/libartpalette` | `platform/system/libartpalette` | pdk |  |
| `system/libbase` | `platform/system/libbase` | pdk |  |
| `system/libcppbor` | `platform/system/libcppbor` | pdk |  |
| `system/libfmq` | `platform/system/libfmq` | pdk |  |
| `system/libhidl` | `platform/system/libhidl` | pdk,sysui-studio |  |
| `system/libhwbinder` | `platform/system/libhwbinder` | pdk |  |
| `system/libprocinfo` | `platform/system/libprocinfo` | pdk |  |
| `system/librustutils` | `platform/system/librustutils` | pdk |  |
| `system/libskuconfig` | `platform/system/libskuconfig` | pdk |  |
| `system/libsysprop` | `platform/system/libsysprop` | pdk |  |
| `system/libueventd-rs` | `platform/system/libueventd-rs` | pdk |  |
| `system/libufdt` | `platform/system/libufdt` | pdk |  |
| `system/liburingutils` | `platform/system/liburingutils` | pdk |  |
| `system/libvintf` | `platform/system/libvintf` | pdk |  |
| `system/libziparchive` | `platform/system/libziparchive` | pdk |  |
| `system/linkerconfig` | `platform/system/linkerconfig` | pdk |  |
| `system/logging` | `platform/system/logging` | pdk |  |
| `system/media` | `platform/system/media` | pdk |  |
| `system/memory/amemdiff` | `platform/system/memory/amemdiff` | pdk |  |
| `system/memory/guardian` | `platform/system/memory/guardian` | pdk |  |
| `system/memory/libdmabufheap` | `platform/system/memory/libdmabufheap` | pdk |  |
| `system/memory/libion` | `platform/system/memory/libion` | pdk |  |
| `system/memory/libmeminfo` | `platform/system/memory/libmeminfo` | pdk |  |
| `system/memory/libmemtrack` | `platform/system/memory/libmemtrack` | pdk |  |
| `system/memory/libmemunreachable` | `platform/system/memory/libmemunreachable` | pdk |  |
| `system/memory/libwrapfd` | `platform/system/memory/libwrapfd` | pdk |  |
| `system/memory/lmkd` | `platform/system/memory/lmkd` | pdk |  |
| `system/memory/mmd` | `platform/system/memory/mmd` | pdk |  |
| `system/netd` | `platform/system/netd` | pdk |  |
| `system/nvram` | `platform/system/nvram` | pdk |  |
| `system/secretkeeper` | `platform/system/secretkeeper` | pdk |  |
| `system/secure_element` | `platform/system/secure_element` | pdk |  |
| `system/security` | `platform/system/security` | pdk |  |
| `system/see/authmgr` | `platform/system/see/authmgr` | pdk |  |
| `system/sepolicy` | `platform/system/sepolicy` | pdk |  |
| `system/server_configurable_flags` | `platform/system/server_configurable_flags` | pdk |  |
| `system/software_defined_vehicle/automotive_services` | `platform/system/software_defined_vehicle/automotive_services` | swcar,pdk |  |
| `system/software_defined_vehicle/common` | `platform/system/software_defined_vehicle/common` | swcar,pdk |  |
| `system/software_defined_vehicle/health_monitor` | `platform/system/software_defined_vehicle/health_monitor` | swcar,pdk |  |
| `system/software_defined_vehicle/lifecycle_management` | `platform/system/software_defined_vehicle/lifecycle_management` | swcar,pdk |  |
| `system/software_defined_vehicle/middleware` | `platform/system/software_defined_vehicle/middleware` | swcar,pdk |  |
| `system/software_defined_vehicle/orchestration` | `platform/system/software_defined_vehicle/orchestration` | swcar,pdk |  |
| `system/software_defined_vehicle/platform` | `platform/system/software_defined_vehicle/platform` | swcar,pdk |  |
| `system/software_defined_vehicle/samples` | `platform/system/software_defined_vehicle/samples` | swcar,pdk |  |
| `system/software_defined_vehicle/sdv_gateway` | `platform/system/software_defined_vehicle/sdv_gateway` | swcar,pdk |  |
| `system/software_defined_vehicle/service_bundles_registry` | `platform/system/software_defined_vehicle/service_bundles_registry` | swcar,pdk |  |
| `system/software_defined_vehicle/some_ip` | `platform/system/software_defined_vehicle/some_ip` | swcar,pdk |  |
| `system/software_defined_vehicle/telemetry` | `platform/system/software_defined_vehicle/telemetry` | swcar,pdk |  |
| `system/software_defined_vehicle/tools` | `platform/system/software_defined_vehicle/tools` | swcar,pdk |  |
| `system/software_defined_vehicle/update_manager` | `platform/system/software_defined_vehicle/update_manager` | swcar,pdk |  |
| `system/software_defined_vehicle/vpm` | `platform/system/software_defined_vehicle/vpm` | swcar,pdk |  |
| `system/software_defined_vehicle/vsidl` | `platform/system/software_defined_vehicle/vsidl` | swcar,pdk |  |
| `system/teeui` | `platform/system/teeui` | pdk |  |
| `system/testing/gtest_extras` | `platform/system/testing/gtest_extras` | pdk |  |
| `system/timezone` | `platform/system/timezone` | pdk |  |
| `system/tools/aidl` | `platform/system/tools/aidl` | pdk |  |
| `system/tools/hidl` | `platform/system/tools/hidl` | pdk |  |
| `system/tools/mkbootimg` | `platform/system/tools/mkbootimg` | pdk |  |
| `system/tools/sysprop` | `platform/system/tools/sysprop` | pdk |  |
| `system/tools/xsdc` | `platform/system/tools/xsdc` | pdk |  |
| `system/unwinding` | `platform/system/unwinding` | pdk |  |
| `system/update_engine` | `platform/system/update_engine` | pdk |  |
| `system/usb` | `platform/system/usb` | pdk |  |
| `system/usb_info_tools` | `platform/system/usb_info_tools` | pdk |  |
| `system/vold` | `platform/system/vold` | pdk |  |
| `system/weaver` | `platform/system/weaver` | pdk |  |
| `system/zygote` | `platform/system/zygote` | pdk |  |
| `test/app_compat/csuite` | `platform/test/app_compat/csuite` | pdk |  |
| `test/catbox` | `platform/test/catbox` | pdk |  |
| `test/cts-root` | `platform/test/cts-root` | pdk-arsp-ag-sot,pdk-arsp-common |  |
| `test/dittosuite` | `platform/test/dittosuite` | pdk |  |
| `test/mlts/benchmark` | `platform/test/mlts/benchmark` | pdk |  |
| `test/mlts/models` | `platform/test/mlts/models` | pdk |  |
| `test/robolectric-extensions` | `platform/test/robolectric-extensions` | pdk-cw-fs,pdk-fs,sysui-studio |  |
| `test/suite_harness` | `platform/test/suite_harness` | cts,pdk-cw-fs,pdk-fs |  |
| `test/vts` | `platform/test/vts` | vts,pdk |  |
| `test/vts-testcase/hal` | `platform/test/vts-testcase/hal` | vts,pdk |  |
| `test/vts-testcase/kernel` | `platform/test/vts-testcase/kernel` | vts,pdk |  |
| `test/vts-testcase/nbu` | `platform/test/vts-testcase/nbu` | vts,projectarch,pdk |  |
| `test/vts-testcase/performance` | `platform/test/vts-testcase/performance` | vts,projectarch,pdk |  |
| `test/vts-testcase/security` | `platform/test/vts-testcase/security` | vts,projectarch,pdk |  |
| `test/vts-testcase/vndk` | `platform/test/vts-testcase/vndk` | vts,pdk |  |
| `toolchain/pgo-profiles` | `toolchain/pgo-profiles` | pdk | depth=1 |
| `tools/aadevtools` | `platform/tools/aadevtools` | pdk |  |
| `tools/acloud` | `platform/tools/acloud` | tools,vts,projectarch,pdk,tradefed |  |
| `tools/apifinder` | `platform/tools/apifinder` | pdk,tools |  |
| `tools/apksig` | `platform/tools/apksig` | pdk,tradefed |  |
| `tools/apkzlib` | `platform/tools/apkzlib` | pdk,tradefed |  |
| `tools/asuite` | `platform/tools/asuite` | pdk,sysui-studio |  |
| `tools/carrier_settings` | `platform/tools/carrier_settings` | tools |  |
| `tools/content_addressed_storage/prebuilts` | `platform/tools/content_addressed_storage/prebuilts` | pdk,tools | depth=1 |
| `tools/currysrc` | `platform/tools/currysrc` | pdk |  |
| `tools/deviceinfra/prebuilts` | `platform/tools/deviceinfra/prebuilts` | pdk,tools | depth=1 |
| `tools/dexter` | `platform/tools/dexter` | tools,pdk-cw-fs,pdk-fs |  |
| `tools/doc_generation` | `platform/tools/doc_generation` | tools,pdk |  |
| `tools/external/fat32lib` | `platform/tools/external/fat32lib` | tools |  |
| `tools/external_updater` | `platform/tools/external_updater` | tools |  |
| `tools/libpts` | `platform/tools/libpts` | pdk |  |
| `tools/lint_checks` | `platform/tools/lint_checks` | pdk |  |
| `tools/loganalysis` | `platform/tools/loganalysis` | nopresubmit,pdk,tradefed |  |
| `tools/mainline` | `platform/tools/mainline` | tools |  |
| `tools/metalava` | `platform/tools/metalava` | pdk,tools |  |
| `tools/ndkports` | `platform/tools/ndkports` | pdk |  |
| `tools/netsim` | `platform/tools/netsim` | pdk |  |
| `tools/platform-compat` | `tools/platform-compat` | pdk-cw-fs,pdk-fs,pdk,sysui-studio |  |
| `tools/repohooks` | `platform/tools/repohooks` | adt-infra,cts,developers,motodev,pdk,tools,tradefed,sysui-studio |  |
| `tools/rootcanal` | `platform/tools/rootcanal` | pdk |  |
| `tools/rr_prebuilt` | `platform/tools/rr_prebuilt` | pdk | depth=1 |
| `tools/security` | `platform/tools/security` | pdk,tools |  |
| `tools/strictdeps` | `platform/tools/strictdeps` | pdk |  |
| `tools/test/connectivity` | `platform/tools/test/connectivity` | pdk |  |
| `tools/test/desktop/mobly` | `platform/tools/test/desktop/mobly` | pdk |  |
| `tools/test/mobly_extensions` | `platform/tools/test/mobly_extensions` | pdk |  |
| `tools/test/mobly_snippets` | `platform/tools/test/mobly_snippets` | pdk |  |
| `tools/test/openhst` | `platform/tools/test/openhst` | tools |  |
| `tools/tradefederation/contrib` | `platform/tools/tradefederation/contrib` | pdk,tradefed |  |
| `tools/tradefederation/core` | `platform/tools/tradefederation` | pdk,tradefed |  |
| `tools/tradefederation/prebuilts` | `platform/tools/tradefederation/prebuilts` | pdk,tradefed | depth=1 |
| `tools/treble` | `platform/tools/treble` | tools,pdk |  |
| `tools/trebuchet` | `platform/tools/trebuchet` | tools,cts,pdk,pdk-cw-fs,pdk-fs |  |
| `trusty/device/arm/generic-arm64` | `trusty/device/arm/generic-arm64` | trusty,pdk |  |
| `trusty/device/arm/vexpress-a15` | `trusty/device/arm/vexpress-a15` | trusty,pdk |  |
| `trusty/device/common` | `trusty/device/common` | trusty,pdk |  |
| `trusty/device/desktop` | `trusty/device/desktop` | android-desktop,pdk,trusty |  |
| `trusty/device/nxp/imx7d` | `trusty/device/nxp/imx7d` | trusty,pdk |  |
| `trusty/device/x86/generic-x86_64` | `trusty/device/x86/generic-x86_64` | trusty,pdk |  |
| `trusty/hardware/nxp` | `trusty/lk/nxp` | trusty,pdk |  |
| `trusty/host/common` | `trusty/host/common` | trusty,pdk | linkfile bazel/WORKSPACE.bazel -> trusty/WORKSPACE.bazel; linkfile bazel/bazelrc -> trusty/.bazelrc |
| `trusty/kernel` | `trusty/lk/trusty` | trusty,pdk |  |
| `trusty/user/app/authmgr` | `trusty/app/authmgr` | trusty,pdk |  |
| `trusty/user/app/avb` | `trusty/app/avb` | trusty,pdk |  |
| `trusty/user/app/cast-auth` | `trusty/app/cast-auth` | trusty,pdk |  |
| `trusty/user/app/confirmationui` | `trusty/app/confirmationui` | trusty,pdk |  |
| `trusty/user/app/gatekeeper` | `trusty/app/gatekeeper` | trusty,pdk |  |
| `trusty/user/app/keymaster` | `trusty/app/keymaster` | trusty,pdk |  |
| `trusty/user/app/keymint` | `trusty/app/keymint` | trusty,pdk |  |
| `trusty/user/app/sample` | `trusty/app/sample` | trusty,pdk |  |
| `trusty/user/app/secretkeeper` | `trusty/app/secretkeeper` | trusty,pdk |  |
| `trusty/user/app/storage` | `trusty/app/storage` | trusty,pdk |  |
| `trusty/user/base` | `trusty/lib` | trusty,pdk |  |
| `trusty/user/desktop` | `trusty/user/desktop` | android-desktop,pdk,trusty |  |
| `trusty/vendor/google/aosp` | `trusty/vendor/google/aosp` | trusty,pdk | copyfile lk_inc.mk -> lk_inc.mk |
