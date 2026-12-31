# Build infrastructure and remote AOSP build server

## Separation of responsibilities

- **Developer workstation / runtime host (this machine):** Rust host runtime
  build and tests, configuration, running the runtime bundle, local sandbox
  reproduction, UI/Wayland testing. It is not sized for AOSP/Soong.
- **Remote AOSP build server / CI:** pinned-source checkout at
  `android/upstream.lock.toml`, AOSP/Soong build of the minimal runtime
  closure, generation of Bionic-target artifacts, bundle staging, SBOM and
  checksums, and publication to an artifact cache. No Android runtime host
  privileges are needed there beyond build isolation.
- **Artifact cache:** immutable, content-addressed runtime bundles and build
  logs keyed by source commit + patch series + toolchain pins + product/config
  selection. Runtime hosts download and verify a bundle instead of building
  AOSP.

## Current status

- GitHub Actions workflow `.github/workflows/release.yml` runs only on version
  tags (`v*`) or manual dispatch (never on ordinary commits); it builds the
  installable Android image and single-file host binary, caches the baseline
  SDK zip, Cargo/AOSP caches and build outputs, and uploads an artifact to the
  rolling `latest` GitHub Release only when its checksum changed.
- `scripts/build-image.sh` is the local/CI image builder. It reuses the cached
  verified baseline archive, assembles the patched runtime bundle through
  `scripts/assemble-bundle.sh`, optionally patches verified GApps at build
  time, and emits a reproducible `DroidLayer-android-17-x86_64.tar.gz` with
  `.sha256` and JSON metadata.
- `toolchains.toml` records the verified local host toolchain and the Android
  SDK/NDK package pins used for Phase 1 validation. It is the seed for CI pins,
  not a claim that an AOSP build has run.
- Milestone 1 verification uses the official prebuilt Android 17 SDK system
  image payload. Every bundle manifest records `provenance = "official-android-17-...`"
  for such development stages so it cannot be confused with a pinned-source
  release build.
- The runtime bundle contract consumed by the host runtime is defined in
  `README.md`. A production stage tool must emit that layout
  (system, system_ext, product, vendor, apex, linkerconfig, property_info,
  manifest.toml) plus checksums/SBOM/source-offer metadata.

## Planned build-server contract

1. **Inputs are locked and explicit:** checked-out source at the manifest commit
   in `android/upstream.lock.toml` plus any pinned fork patch series, a
   committed product/config description for the x86_64 Android 17 runtime
   bundle, and `build/toolchains.toml`. No floating branches or unpinned
   toolchains.
2. **Build environment:** containerized or disposable CI image on the build
   server with pinned OS packages, JDK, Clang/LLVM, Rust (AOSP toolchain),
   Soong and Python versions; record image digest and tool versions in build
   provenance. (This is build infrastructure, not an Android runtime container.)
3. **Cache key:** hash of manifest commit, patch-series content, toolchain file,
   build config, and build scripts. Cache entries are immutable and include the
   resulting runtime bundle tar.zst, per-file SHA-256 manifest, SBOM
   (CycloneDX/SPDX), license notices/source offer pointers, and build logs.
4. **Outputs:** staged runtime bundle archive + manifest + checksums/SBOM +
   build attestation/provenance. The runtime host refuses bundles whose files
   fail checksum verification once verification tooling lands.
5. **Reproducibility:** rebuild from the same lock in a clean workspace and
   compare normalized artifacts/checksums; differences must be explained by
   documented non-determinism and tracked as failures when they affect shipped
   binaries.
6. **Host/target separation:** host Rust crates build with the pinned glibc
   toolchain; Android guest code builds against Bionic with AOSP/Soong or the
   pinned NDK as appropriate. Guest crates must not depend on host glibc crates
   and host crates must not link Bionic or AOSP libraries.

## Local reproduction vs. production provenance

Local `scripts/phase2/stage-dev-bundle.sh` symlinks the extracted Phase 1
prebuilt payload into the runtime bundle layout solely to run host runtime
acceptance tests. It must never be used to claim a pinned-source build or ship a
release. Release bundles must carry pinned-source provenance and verified
Artifact cache metadata.
