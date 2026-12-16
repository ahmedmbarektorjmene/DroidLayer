# Packaging (future)

This directory is reserved for release packaging of the host runtime and the
Android 17 runtime bundle. No release package exists yet.

Planned separation:

- Host runtime binaries (`andlinkd`, `andlink`, `andlink-sandbox`) packaged
  for supported Linux x86_64 distributions (for example an Arch/CachyOS
  PKGBUILD), with a user service definition for `andlinkd` and udev/runtime
  prerequisites documented by `andlink doctor`.
- Runtime bundle archive (`.tar.zst`) built by the remote AOSP build pipeline,
  carrying pinned-source provenance, file checksums, SBOM, third-party notices
  and any required source-offer information. The host runtime installs bundles
  under a content-addressed path and verifies their manifest before launch.
- No Phase 1 experiment shims, prebuilt payloads of unclear provenance, or
  development symlinks may be included in release packages.

Release packaging is gated on blockers B1-B13 and the Phase 2 milestones in
`docs/phase-2/implementation-plan.md`.
