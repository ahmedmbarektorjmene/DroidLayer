# Packaging

This directory contains the systemd user unit template used by
`scripts/install-system.sh`. Release packages for the host runtime and the
Android 17 runtime bundle are not built yet.

Current host installer capabilities:

- `scripts/install-system.sh` atomically installs `droidlinux`, `droidlinuxd`,
  `droidlinux-presenter` and `droidlinux-sandbox` into `$PREFIX/bin`, renders
  `packaging/droidlinuxd.service.in`
  into the systemd user unit directory, and can initialize the per-user config
  from `--bundle PATH`.
- `packaging/droidlinux-config.toml.in` is the canonical runtime task list and
  boot-property template embedded by `droidlinux init`.
- Supports `--prefix`, `--destdir` for packaging/tests, `--no-build`,
  `--force-config`, and `--uninstall` (which preserves user config, runtime
  data and APKs). `--enable-service` restarts the unit so reinstallations
  activate the new binaries and config.

Arch/CachyOS split package:

- `packaging/PKGBUILD` builds two mutually exclusive packages from the checked
  out runtime tree:
  - `droidlinux`: host runtime binaries and the `droidlinuxd` user unit without
    Google Apps. It conflicts with `droidlinux-gapps`.
  - `droidlinux-gapps`: the same runtime plus the curated Play Store / Google
    Play services / Google Services Framework overlay under
    `/opt/droidlinux/gapps`. It conflicts with `droidlinux` and provides
    `droidlinux`/`droidlinux-runtime`.
- Build from a checkout with `cd packaging && makepkg` (place
  `LiteGapps-x86_64-17.0-20261204-official.zip` in `SRCDEST` to reuse an
  existing download). Set `DROIDLINUX_REPO` to a published repository URL for a
  release build.
- The runtime bundle is still provisioned separately from the host package with
  `droidlinux init` (default bundle path `/opt/droidlinux`; see the bundle
  contract below). The package installs the supplementary GApps assets under
  `/usr/share/droidlinux/gapps`, and `droidlinux init --gapps
  --gapps-archive PATH` merges the verified Google packages into the bundle's
  `product/` and `system_ext/`. GApps contents and verification evidence are
  documented in `packaging/gapps/README.md`.

Planned separation:

- Runtime bundle archive (`.tar.zst`) built by the remote AOSP build pipeline,
  carrying pinned-source provenance, file checksums, SBOM, third-party notices
  and any required source-offer information. The host runtime installs bundles
  under a content-addressed path and verifies their manifest before launch.
- No Phase 1 experiment shims, prebuilt payloads of unclear provenance, or
  development symlinks may be included in release packages.

Release packaging is gated on blockers B1-B13 and the Phase 2 milestones in
`android/README.md`.
