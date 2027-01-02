#!/usr/bin/env bash
# Install or remove the DroidLayer host runtime system integration.
#
# Installs the single-file droidlayer host binary (with embedded daemon,
# presenter, sandbox and GPU helpers) into PREFIX/bin, installs a systemd user
# unit by default, and can initialize the per-user config with --bundle.
# Installation is idempotent and replaces binaries atomically. DESTDIR is
# supported for packaging and tests.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
SERVICE_TEMPLATE="$ROOT/packaging/droidlayerd.service.in"
INSTALLER_TEMPLATE="$ROOT/packaging/droidlayer-installer.desktop.in"
MIME_TEMPLATE="$ROOT/packaging/droidlayer-mime.xml"

PREFIX=""
DESTDIR="${DESTDIR:-}"
DO_BUILD=1
OFFLINE=1
DO_SYSTEMD=1
UNIT_DIR=""
BUNDLE=""
CONFIG=""
FORCE_CONFIG=0
ENABLE_SERVICE=0
UNINSTALL=0

usage() {
  cat <<'EOF'
usage: scripts/install-system.sh [OPTIONS]

Options:
  --prefix PATH        Installation prefix (default: /usr/local as root,
                       $HOME/.local as a regular user)
  --destdir PATH       Stage files under PATH (for packaging/tests)
  --no-build           Use existing target/release binaries
  --online             Allow Cargo network access while building
  --unit-dir PATH      systemd user unit directory override
  --no-systemd         Do not install the systemd user unit
  --bundle PATH        Initialize config for this runtime bundle if missing
  --config PATH        Config path for --bundle (default: user config path)
  --force-config       Overwrite an existing config when used with --bundle
  --enable-service     Reload and enable/start droidlayerd.service (user systemd)
  --uninstall          Remove installed binaries and the systemd user unit
  -h, --help           Show this help

The installer never removes user config, runtime data, or installed APKs.
EOF
}

die() {
  echo "install-system: $*" >&2
  exit 1
}

need_arg() {
  local opt="$1" val="${2:-}"
  [ -n "$val" ] || die "option $opt requires a value"
  printf '%s' "$val"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --destdir) DESTDIR="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --no-build) DO_BUILD=0; shift ;;
    --online) OFFLINE=0; shift ;;
    --unit-dir) UNIT_DIR="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --no-systemd) DO_SYSTEMD=0; shift ;;
    --bundle) BUNDLE="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --config) CONFIG="$(need_arg "$1" "${2:-}")"; shift 2 ;;
    --force-config) FORCE_CONFIG=1; shift ;;
    --enable-service) ENABLE_SERVICE=1; shift ;;
    --uninstall) UNINSTALL=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

if [ -n "$CONFIG" ] && [ -z "$BUNDLE" ]; then
  die "--config requires --bundle"
fi
if [ -n "$BUNDLE" ] && [ -n "${DESTDIR%/}" ]; then
  die "--bundle cannot be combined with --destdir (config is per-user)"
fi

if [ -z "$PREFIX" ]; then
  if [ "$(id -u)" -eq 0 ]; then
    PREFIX="/usr/local"
  else
    [ -n "${HOME:-}" ] || die "HOME is unset; pass --prefix explicitly"
    PREFIX="$HOME/.local"
  fi
fi
case "$PREFIX" in
  /*) ;;
  *) die "--prefix must be an absolute path" ;;
esac
# Normalize trailing slashes without turning "/" into an empty string.
while [ "$PREFIX" != "/" ] && [ "${PREFIX%/}" != "$PREFIX" ]; do
  PREFIX="${PREFIX%/}"
done

join_path() {
  local base="$1" sub="$2"
  if [ "$base" = "/" ]; then
    printf '/%s' "$sub"
  else
    printf '%s/%s' "$base" "$sub"
  fi
}

DEST="${DESTDIR%/}"
BIN_REAL="$(join_path "$PREFIX" bin)"
BIN_DIR="${DEST}${BIN_REAL}"
APPS_REAL="$(join_path "$PREFIX" share/applications)"
APPS_DIR="${DEST}${APPS_REAL}"
MIME_REAL="$(join_path "$PREFIX" share/mime/packages)"
MIME_DIR="${DEST}${MIME_REAL}"

if [ "$DO_SYSTEMD" -eq 1 ]; then
  if [ -z "$UNIT_DIR" ]; then
    if [ "$PREFIX" = "${HOME:-}/.local" ]; then
      UNIT_REAL="${XDG_CONFIG_HOME:-${HOME}/.config}/systemd/user"
    else
      UNIT_REAL="$(join_path "$PREFIX" lib/systemd/user)"
    fi
  else
    case "$UNIT_DIR" in
      /*) ;;
      *) die "--unit-dir must be an absolute path" ;;
    esac
    UNIT_REAL="${UNIT_DIR%/}"
  fi
  UNIT_DIR_STAGED="${DEST}${UNIT_REAL}"
fi

install_atomic() {
  local src="$1" dst="$2" mode="$3"
  local dir tmp
  dir="$(dirname "$dst")"
  mkdir -p "$dir"
  tmp="$dir/.$(basename "$dst").new.$$"
  cp -f "$src" "$tmp"
  chmod "$mode" "$tmp"
  mv -f "$tmp" "$dst"
}

reload_user_systemd() {
  [ -z "$DEST" ] || return 0
  [ -n "${XDG_RUNTIME_DIR:-}" ] || return 0
  command -v systemctl >/dev/null 2>&1 || return 0
  systemctl --user daemon-reload >/dev/null 2>&1 || return 0
}

reload_desktop_integration() {
  [ -z "$DEST" ] || return 0
  if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$(dirname "$MIME_REAL")" >/dev/null 2>&1 || true
  fi
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_REAL" >/dev/null 2>&1 || true
  fi
}

install_default_associations() {
  [ -z "$DEST" ] || return 0
  command -v python3 >/dev/null 2>&1 || return 0
  local list="$APPS_DIR/mimeapps.list"
  local tmp="$APPS_DIR/.mimeapps.list.new.$$"
  python3 - "$list" "$tmp" <<'PY' || return 0
import os
import sys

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

if [ "$UNINSTALL" -eq 1 ]; then
  if [ -z "$DEST" ] && [ -n "${XDG_RUNTIME_DIR:-}" ] && command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now droidlayerd.service >/dev/null 2>&1 || true
  fi
  for bin in droidlayer droidlayerd droidlayer-presenter droidlayer-sandbox droidlayer-gpu-server droidlayer-gpu-allocator droidlayer-audio-bridge; do
    rm -f "$BIN_DIR/$bin"
  done
  rm -f "$(join_path "$PREFIX" share/icons/hicolor/scalable/apps)/droidlayer.svg"
  rm -f "$APPS_DIR/droidlayer-installer.desktop"
  rm -f "$MIME_DIR/droidlayer-installer.xml"
  if [ "$DO_SYSTEMD" -eq 1 ]; then
    rm -f "$UNIT_DIR_STAGED/droidlayerd.service"
  fi
  reload_user_systemd
  reload_desktop_integration
  echo "install-system: removed DroidLayer binaries from $BIN_REAL"
  if [ "$DO_SYSTEMD" -eq 1 ]; then
    echo "install-system: removed systemd user unit from $UNIT_REAL"
  fi
  echo "install-system: user config, runtime data and installed APKs were preserved"
  exit 0
fi

if [ "$DO_BUILD" -eq 1 ]; then
  command -v cargo >/dev/null 2>&1 || die "cargo not found in PATH (or use --no-build)"
  echo "install-system: building release binaries"
  if [ "$OFFLINE" -eq 1 ]; then
    (cd "$ROOT" && cargo build --release --workspace --offline)
  else
    (cd "$ROOT" && cargo build --release --workspace)
  fi
fi

RELEASE_DIR="${CARGO_TARGET_DIR:-$ROOT/target}/release"
if [ "$DO_BUILD" -eq 1 ]; then
  scripts/build-audio-bridge.sh --output "$RELEASE_DIR/droidlayer-audio-bridge"
fi
for bin in droidlayer droidlayerd droidlayer-presenter droidlayer-sandbox; do
  [ -x "$RELEASE_DIR/$bin" ] || die "missing $RELEASE_DIR/$bin (run without --no-build or build the workspace first)"
done

# Build the single-file binary with the companion helpers embedded.
if [ "$DO_BUILD" -eq 1 ]; then
  if [ "$OFFLINE" -eq 1 ]; then
    (cd "$ROOT" && DROIDLAYER_EMBED_BINARIES_DIR="$RELEASE_DIR" cargo build --release -p DroidLayer --offline)
  else
    (cd "$ROOT" && DROIDLAYER_EMBED_BINARIES_DIR="$RELEASE_DIR" cargo build --release -p DroidLayer)
  fi
fi

install_atomic "$RELEASE_DIR/droidlayer" "$BIN_DIR/droidlayer" 0755
"$BIN_DIR/droidlayer" version >/dev/null || die "installed droidlayer binary failed to start"

if [ -f "$ROOT/assets/DroidLayer.svg" ]; then
  ICON_DIR="${DEST}${PREFIX%/}/share/icons/hicolor/scalable/apps"
  if [ "$PREFIX" = "/" ]; then
    ICON_DIR="${DEST}/share/icons/hicolor/scalable/apps"
  fi
  mkdir -p "$ICON_DIR"
  install_atomic "$ROOT/assets/DroidLayer.svg" "$ICON_DIR/droidlayer.svg" 0644
fi

escaped_bin="$(printf '%s' "$BIN_REAL" | sed 's/[\\&|]/\\&/g')"
if [ "$DO_SYSTEMD" -eq 1 ]; then
  [ -f "$SERVICE_TEMPLATE" ] || die "missing unit template $SERVICE_TEMPLATE"
  mkdir -p "$UNIT_DIR_STAGED"
  tmp="$UNIT_DIR_STAGED/.droidlayerd.service.new.$$"
  sed "s|@BINDIR@|${escaped_bin}|g" "$SERVICE_TEMPLATE" >"$tmp"
  chmod 0644 "$tmp"
  mv -f "$tmp" "$UNIT_DIR_STAGED/droidlayerd.service"
  reload_user_systemd
fi

[ -f "$INSTALLER_TEMPLATE" ] || die "missing installer desktop template $INSTALLER_TEMPLATE"
[ -f "$MIME_TEMPLATE" ] || die "missing MIME template $MIME_TEMPLATE"
mkdir -p "$APPS_DIR" "$MIME_DIR"
tmp="$APPS_DIR/.droidlayer-installer.desktop.new.$$"
sed "s|@BINDIR@|${escaped_bin}|g" "$INSTALLER_TEMPLATE" >"$tmp"
chmod 0644 "$tmp"
mv -f "$tmp" "$APPS_DIR/droidlayer-installer.desktop"
install_atomic "$MIME_TEMPLATE" "$MIME_DIR/droidlayer-installer.xml" 0644
install_default_associations
reload_desktop_integration
if [ -z "$DEST" ] && [ "$(id -u)" -ne 0 ] && command -v xdg-mime >/dev/null 2>&1; then
  for mime_type in \
    application/vnd.android.package-archive \
    application/vnd.android.bundle \
    application/x-xapk \
    application/vnd.apkm
  do
    xdg-mime default droidlayer-installer.desktop "$mime_type" >/dev/null 2>&1 || true
  done
fi
if [ -z "$DEST" ] && [ "$(id -u)" -ne 0 ] && command -v kbuildsycoca6 >/dev/null 2>&1; then
  kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
fi

if [ -n "$BUNDLE" ]; then
  case "$BUNDLE" in
    /*) ;;
    *) BUNDLE="$(cd "$(dirname "$BUNDLE")" && pwd)/$(basename "$BUNDLE")" ;;
  esac
  [ -f "$BUNDLE/manifest.toml" ] || die "bundle manifest not found: $BUNDLE/manifest.toml"
  if [ -z "$CONFIG" ]; then
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ]; then
      die "run --bundle as the desktop user, or pass --config explicitly"
    fi
    CONFIG="${XDG_CONFIG_HOME:-${HOME}/.config}/droidlayer/config.toml"
  fi
  if [ -e "$CONFIG" ] && [ "$FORCE_CONFIG" -ne 1 ]; then
    echo "install-system: config already exists at $CONFIG (use --force-config to replace)"
  else
    mkdir -p "$(dirname "$CONFIG")"
    if [ "$FORCE_CONFIG" -eq 1 ]; then
      "$BIN_DIR/droidlayer" --config "$CONFIG" init --bundle "$BUNDLE" --force >/dev/null
    else
      "$BIN_DIR/droidlayer" --config "$CONFIG" init --bundle "$BUNDLE" >/dev/null
    fi
    echo "install-system: wrote config $CONFIG"
  fi
fi

echo "install-system: installed binaries into $BIN_REAL"
if [ "$DO_SYSTEMD" -eq 1 ]; then
  echo "install-system: installed systemd user unit into $UNIT_REAL"
fi
echo "install-system: installed APK/XAPK/APKS/APKM double-click handlers into $APPS_REAL and $MIME_REAL"
case ":${PATH}:" in
  *":$BIN_REAL:"*) ;;
  *) echo "install-system: note: $BIN_REAL is not currently in PATH" ;;
esac

if [ "$ENABLE_SERVICE" -eq 1 ]; then
  [ -z "$DEST" ] || die "--enable-service cannot be combined with --destdir"
  command -v systemctl >/dev/null 2>&1 || die "systemctl not found"
  systemctl --user daemon-reload
  systemctl --user enable droidlayerd.service
  systemctl --user restart droidlayerd.service
  echo "install-system: enabled and (re)started droidlayerd.service"
fi
