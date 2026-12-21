# Packaging

This directory contains the systemd user unit template used by
`scripts/install-system.sh`. Release packages for the host runtime and the
Android 17 runtime bundle are not built yet.

Current host installer capabilities:

- `scripts/install-system.sh` atomically installs `andlink`, `andlinkd`,
  `andlink-presenter` and `andlink-sandbox` into `$PREFIX/bin`, renders
  `packaging/andlinkd.service.in`
  into the systemd user unit directory, and can initialize the per-user config
  from `--bundle PATH`.
- `packaging/andlink-config.toml.in` is the canonical runtime task list and
  boot-property template embedded by `andlink init`.
- Supports `--prefix`, `--destdir` for packaging/tests, `--no-build`,
  `--force-config`, and `--uninstall` (which preserves user config, runtime
  data and APKs). `--enable-service` restarts the unit so reinstallations
  activate the new binaries and config.

Planned separation:

- Host runtime binaries (`andlinkd`, `andlink`, `andlink-presenter`,
  `andlink-sandbox`) packaged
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
`android/README.md`.
