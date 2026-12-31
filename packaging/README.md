# Packaging

DroidLayer is distributed as a single self-contained `droidlayer` binary and
one installable Android 17 x86_64 image, both published on GitHub Releases.
There is no Arch PKGBUILD and no distro-specific package build.

- `scripts/install.sh` installs the latest release binary on Arch, Fedora,
  Debian and derivatives, verifies its SHA-256, installs the systemd user unit
  and desktop/MIME handlers. It does not build packages or patch Android.
- `scripts/install-system.sh` is the local source-checkout installer used by
  developers; it embeds the companion daemon/presenter/sandbox/GPU helpers into
  the single `droidlayer` binary before installing it.
- `packaging/droidlayerd.service.in` is the systemd user unit template. It
  runs `droidlayer --internal-daemon`.
- `packaging/droidlayer-config.toml.in` is the canonical runtime task list and
  boot-property template rendered by the first-run installer.
- `packaging/droidlayer-installer.desktop.in` and
  `packaging/droidlayer-mime.xml` register APK/APKS/XAPK/APKM handlers.
- `packaging/gapps/overlay` contains the supplementary Android permission
  files used when patching a user-supplied verified LiteGapps archive into the
  Android system image during installation. GApps are not shipped as a
  separate image.

The first launch of the GUI installs the Android image under
`~/.local/share/droidlayer/image` and writes the per-user configuration to
`~/.config/droidlayer/config.toml`. User data, app data and installed images
are preserved across binary updates.
