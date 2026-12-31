# Packaging

This directory contains the systemd user unit template used by
`scripts/install-system.sh`. Release packages for the host runtime and the
Android 17 runtime bundle are not built yet.

Current host installer capabilities:

- `scripts/install-system.sh` atomically installs `droidlayer`, `droidlayerd`,
  `droidlayer-presenter` and `droidlayer-sandbox` into `$PREFIX/bin`, renders
  `packaging/droidlayerd.service.in`
  into the systemd user unit directory, and can initialize the per-user config
  from `--bundle PATH`.
- `packaging/droidlayer-config.toml.in` is the canonical runtime task list and
  boot-property template embedded by `droidlayer init`.
- Supports `--prefix`, `--destdir` for packaging/tests, `--no-build`,
  `--force-config`, and `--uninstall` (which preserves user config, runtime
  data and APKs). `--enable-service` restarts the unit so reinstallations
  activate the new binaries and config.

Arch/CachyOS split package:

- `packaging/PKGBUILD` builds two mutually exclusive packages from the checked
  out runtime tree:
  - `droidlayer`: host runtime binaries and the `droidlayerd` user unit without
    Google Apps. It conflicts with `droidlayer-gapps`.
  - `droidlayer-gapps`: the same runtime plus the curated Play Store / Google
    Play services / Google Services Framework overlay under
    `/opt/droidlayer/gapps`. It conflicts with `droidlayer` and provides
    `droidlayer`/`droidlayer-runtime`.
- Build from a checkout with `cd packaging && makepkg` (place
  `LiteGapps-x86_64-17.0-20261204-official.zip` in `SRCDEST` to reuse an
  existing download). Set `DROIDLAYER_REPO` to a published repository URL for a
  release build.
- The runtime bundle is still provisioned separately from the host package with
  `droidlayer init` (default bundle path `/opt/droidlayer`; see the bundle
  contract below). The package installs the supplementary GApps assets under
  `/usr/share/droidlayer/gapps`, and `droidlayer init --gapps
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
