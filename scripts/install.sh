#!/usr/bin/env bash
# Cross-distribution DroidLayer installer (Arch, Fedora, Debian and derivatives).
# Downloads the single-file release binary from GitHub Releases, verifies its
# SHA-256, and installs it without building packages or patching Android here.
# The Android system image is installed on first launch of the DroidLayer GUI.
set -Eeuo pipefail
umask 022

REPO="ahmedmbarektorjmene/DroidLayer"
ASSET="droidlayer-linux-x86_64"
SERVICE_NAME="droidlayerd.service"
PREFIX=""
VERSION="latest"
DO_SYSTEMD=1
ENABLE_SERVICE=0
UNINSTALL=0
TMP_DIR=""

die() { printf 'install: ERROR: %s\n' "$*" >&2; exit 1; }
log() { printf 'install: %s\n' "$*"; }
need_value() { [[ $# -ge 2 && -n "$2" ]] || die "$1 requires a value"; }

usage() {
  cat <<'EOF'
Usage: install.sh [options]

Installs the single-file DroidLayer binary from GitHub Releases on Arch,
Fedora, Debian and derivatives. No package manager or PKGBUILD is used.

Options:
  --version TAG        Release tag to install (default: latest release).
  --prefix PATH        Install prefix (default: /usr/local as root,
                       ~/.local as a regular user).
  --no-systemd         Do not install the systemd user unit.
  --enable-service     Reload and enable/start droidlayerd.service.
  --uninstall          Remove the installed binary, unit and desktop files.
                       User config, Android image and app data are preserved.
  -h, --help           Show this help.

Environment:
  DROIDLAYER_INSTALL_PREFIX  Default prefix when --prefix is not passed.
EOF
}

while (($#)); do
  case "$1" in
    --version) need_value "$@"; VERSION="$2"; shift 2 ;;
    --prefix) need_value "$@"; PREFIX="$2"; shift 2 ;;
    --no-systemd) DO_SYSTEMD=0; shift ;;
    --enable-service) ENABLE_SERVICE=1; shift ;;
    --uninstall) UNINSTALL=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (use --help)" ;;
  esac
done

if [[ -z "$PREFIX" ]]; then
  if [[ "${DROIDLAYER_INSTALL_PREFIX:-}" != "" ]]; then
    PREFIX="$DROIDLAYER_INSTALL_PREFIX"
  elif [[ "$(id -u)" -eq 0 ]]; then
    PREFIX="/usr/local"
  else
    [[ -n "${HOME:-}" ]] || die "HOME is unset; pass --prefix explicitly"
    PREFIX="$HOME/.local"
  fi
fi
case "$PREFIX" in
  /*) ;;
  *) die "--prefix must be an absolute path" ;;
esac
while [[ "$PREFIX" != "/" && "${PREFIX%/}" != "$PREFIX" ]]; do
  PREFIX="${PREFIX%/}"
done

join_path() {
  local base="$1" sub="$2"
  if [[ "$base" == "/" ]]; then printf '/%s' "$sub"; else printf '%s/%s' "$base" "$sub"; fi
}
BIN_DIR="$(join_path "$PREFIX" bin)"
APPS_DIR="$(join_path "$PREFIX" share/applications)"
MIME_DIR="$(join_path "$PREFIX" share/mime/packages)"
BIN="$BIN_DIR/droidlayer"

if [[ -n "${XDG_CONFIG_HOME:-}" ]]; then
  UNIT_DIR="$XDG_CONFIG_HOME/systemd/user"
else
  UNIT_DIR="${HOME:-}/.config/systemd/user"
fi
if [[ "$PREFIX" != "${HOME:-}/.local" && "$(id -u)" -eq 0 ]]; then
  UNIT_DIR="$(join_path "$PREFIX" lib/systemd/user)"
fi

detect_distro() {
  local id="" like="" name=""
  if [[ -r /etc/os-release ]]; then
    # shellcheck disable=SC1091
    source /etc/os-release
    id="${ID:-}"
    like="${ID_LIKE:-}"
    name="${PRETTY_NAME:-${NAME:-$id}}"
  fi
  local all=" $id $like "
  if [[ "$all" == *" arch "* || "$all" == *" archlinux "* ]]; then
    printf 'arch'
  elif [[ "$all" == *" fedora "* || "$all" == *" rhel "* || "$all" == *" centos "* ]]; then
    printf 'fedora'
  elif [[ "$all" == *" debian "* || "$all" == *" ubuntu "* ]]; then
    printf 'debian'
  else
    printf 'unknown'
  fi
  printf ':%s' "$name"
}

DISTRO_INFO="$(detect_distro)"
DISTRO="${DISTRO_INFO%%:*}"
DISTRO_NAME="${DISTRO_INFO#*:}"

reload_user_systemd() {
  [[ -n "${XDG_RUNTIME_DIR:-}" ]] || return 0
  command -v systemctl >/dev/null 2>&1 || return 0
  systemctl --user daemon-reload >/dev/null 2>&1 || return 0
}

reload_desktop() {
  if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$(dirname "$MIME_DIR")" >/dev/null 2>&1 || true
  fi
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
  fi
}

install_associations() {
  command -v python3 >/dev/null 2>&1 || return 0
  local list="$APPS_DIR/mimeapps.list"
  local tmp="$APPS_DIR/.mimeapps.list.new.$$"
  mkdir -p "$APPS_DIR"
  python3 - "$list" "$tmp" <<'PY' || return 0
import os, sys
source, target = sys.argv[1], sys.argv[2]
defaults = {
    "application/vnd.android.package-archive": "droidlayer-installer.desktop;",
    "application/vnd.android.bundle": "droidlayer-installer.desktop;",
    "application/x-xapk": "droidlayer-installer.desktop;",
    "application/vnd.apkm": "droidlayer-installer.desktop;",
}
sections = []
if os.path.exists(source):
    with open(source, encoding="utf-8", errors="surrogateescape") as fh:
        for raw in fh:
            line = raw.rstrip("\n")
            if line.startswith("[") and line.endswith("]"):
                sections.append((line[1:-1].strip(), []))
            elif sections:
                sections[-1][1].append(line)
            else:
                sections.append((None, [line]))
found = False
for index, (name, body) in enumerate(sections):
    if name != "Default Applications":
        continue
    found = True
    out = []
    for line in body:
        key = line.split("=", 1)[0].strip() if "=" in line else None
        if key in defaults:
            continue
        out.append(line)
    while out and not out[-1].strip():
        out.pop()
    for key, value in defaults.items():
        out.append(f"{key}={value}")
    sections[index] = (name, out)
if not found:
    sections.append(("Default Applications", [f"{k}={v}" for k, v in defaults.items()]))
with open(target, "w", encoding="utf-8", errors="surrogateescape") as fh:
    for index, (name, body) in enumerate(sections):
        if name is not None:
            if index:
                fh.write("\n")
            fh.write(f"[{name}]\n")
        for line in body:
            fh.write(line + "\n")
PY
  chmod 0644 "$tmp"
  mv -f "$tmp" "$list"
}

write_unit() {
  local dir="$UNIT_DIR" tmp
  mkdir -p "$dir"
  tmp="$dir/.$SERVICE_NAME.new.$$"
  cat > "$tmp" <<EOF
[Unit]
Description=DroidLayer runtime host daemon
Documentation=https://github.com/$REPO
After=graphical-session.target
PartOf=graphical-session.target

[Service]
Type=simple
ExecStart=$BIN --internal-daemon
Restart=on-failure
RestartSec=2
TimeoutStopSec=15
KillMode=mixed

[Install]
WantedBy=default.target
EOF
  chmod 0644 "$tmp"
  mv -f "$tmp" "$dir/$SERVICE_NAME"
}

write_desktop_files() {
  mkdir -p "$APPS_DIR" "$MIME_DIR"
  local tmp="$APPS_DIR/.droidlayer-installer.desktop.new.$$"
  cat > "$tmp" <<EOF
[Desktop Entry]
Type=Application
Name=DroidLayer
Comment=Run Android apps on Linux with native Wayland windows
Exec=$BIN %f
Icon=droidlayer
Terminal=false
Categories=System;Emulator;
MimeType=application/vnd.android.package-archive;application/vnd.android.bundle;application/x-xapk;application/vnd.apkm;
StartupNotify=true
EOF
  chmod 0644 "$tmp"
  mv -f "$tmp" "$APPS_DIR/droidlayer-installer.desktop"
  cat > "$MIME_DIR/droidlayer-installer.xml" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/vnd.android.package-archive">
    <comment>Android application package</comment>
    <glob pattern="*.apk"/>
  </mime-type>
  <mime-type type="application/vnd.android.bundle">
    <comment>Android app bundle</comment>
    <glob pattern="*.apks"/>
  </mime-type>
  <mime-type type="application/x-xapk">
    <comment>Android XAPK package</comment>
    <glob pattern="*.xapk"/>
  </mime-type>
  <mime-type type="application/vnd.apkm">
    <comment>Android APKM bundle</comment>
    <glob pattern="*.apkm"/>
  </mime-type>
</mime-info>
EOF
  install_associations
  reload_desktop
}

if [[ "$UNINSTALL" == 1 ]]; then
  if [[ -n "${XDG_RUNTIME_DIR:-}" ]] && command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now "$SERVICE_NAME" >/dev/null 2>&1 || true
  fi
  rm -f "$BIN" "$UNIT_DIR/$SERVICE_NAME" "$APPS_DIR/droidlayer-installer.desktop" "$MIME_DIR/droidlayer-installer.xml"
  reload_user_systemd
  reload_desktop
  log "removed DroidLayer binaries and desktop integration"
  log "user config, Android image and app data were preserved"
  exit 0
fi

case "$DISTRO" in
  arch|fedora|debian)
    log "detected $DISTRO_NAME ($DISTRO); installing release binary"
    ;;
  *)
    log "warning: $DISTRO_NAME is not Arch, Fedora or Debian; attempting generic Linux install"
    ;;
esac

for cmd in curl sha256sum awk mkdir mv chmod; do
  command -v "$cmd" >/dev/null 2>&1 || die "missing required command: $cmd"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/droidlayer-install.XXXXXX")"
cleanup() {
  local status=$?
  trap - EXIT
  [[ -n "$TMP_DIR" && -d "$TMP_DIR" ]] && rm -rf -- "$TMP_DIR"
  exit "$status"
}
trap cleanup EXIT

if [[ "$VERSION" == "latest" ]]; then
  API_URL="https://api.github.com/repos/$REPO/releases/latest"
else
  API_URL="https://api.github.com/repos/$REPO/releases/tags/$VERSION"
fi
log "querying GitHub release ($VERSION)"
curl -fsSL --retry 3 --connect-timeout 20 \
  -H "Accept: application/vnd.github+json" \
  -H "User-Agent: DroidLayer-installer" \
  "$API_URL" -o "$TMP_DIR/release.json" ||
  die "failed to fetch release metadata from $API_URL"

BIN_URL="$(python3 - "$TMP_DIR/release.json" "$ASSET" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as fh:
    release = json.load(fh)
asset = sys.argv[2]
for item in release.get("assets", []):
    if item.get("name") == asset:
        print(item.get("browser_download_url", ""))
        break
PY
)"
if [[ -z "$BIN_URL" ]]; then
  BIN_URL="$(awk -v asset="$ASSET" '
    $0 ~ "\"name\": \""asset"\"" { found=1 }
    found && /"browser_download_url"/ {
      gsub(/.*"browser_download_url": "/, ""); gsub(/".*/, ""); print; exit
    }
  ' "$TMP_DIR/release.json")"
fi
[[ -n "$BIN_URL" ]] || die "release does not contain asset $ASSET"

SHA_URL="${BIN_URL}.sha256"
log "downloading $ASSET"
curl -fsSL --retry 3 --connect-timeout 20 -H "User-Agent: DroidLayer-installer" \
  "$BIN_URL" -o "$TMP_DIR/$ASSET" || die "failed to download $ASSET"
curl -fsSL --retry 3 --connect-timeout 20 -H "User-Agent: DroidLayer-installer" \
  "$SHA_URL" -o "$TMP_DIR/$ASSET.sha256" ||
  die "release does not contain $ASSET.sha256; refusing unverified binary"

EXPECTED="$(awk '{print $1; exit}' "$TMP_DIR/$ASSET.sha256" | tr 'A-F' 'a-f')"
ACTUAL="$(sha256sum "$TMP_DIR/$ASSET" | awk '{print $1}')"
[[ ${#EXPECTED} -eq 64 ]] || die "invalid checksum file for $ASSET"
[[ "$EXPECTED" == "$ACTUAL" ]] ||
  die "SHA-256 mismatch for $ASSET: expected $EXPECTED, got $ACTUAL"
log "verified SHA-256 $ACTUAL"

mkdir -p "$BIN_DIR"
TMP_BIN="$BIN_DIR/.droidlayer.new.$$"
cp -f "$TMP_DIR/$ASSET" "$TMP_BIN"
chmod 0755 "$TMP_BIN"
mv -f "$TMP_BIN" "$BIN"
"$BIN" version >/dev/null || die "installed binary failed to start"
log "installed $BIN"

if [[ "$DO_SYSTEMD" == 1 ]]; then
  write_unit
  log "installed systemd user unit $UNIT_DIR/$SERVICE_NAME"
  reload_user_systemd
fi
write_desktop_files
log "installed desktop and APK/XAPK/APKS/APKM handlers"

case ":${PATH}:" in
  *":$BIN_DIR:"*) ;;
  *) log "note: $BIN_DIR is not currently in PATH" ;;
esac

if [[ "$ENABLE_SERVICE" == 1 ]]; then
  command -v systemctl >/dev/null 2>&1 || die "systemctl not found"
  systemctl --user daemon-reload
  systemctl --user enable "$SERVICE_NAME"
  systemctl --user restart "$SERVICE_NAME"
  log "enabled and started $SERVICE_NAME"
fi

log "launch 'droidlayer' to install the Android image"