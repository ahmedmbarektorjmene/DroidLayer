#!/usr/bin/env bash
# Verify the pinned frameworks/base patch series (screensaver removal and
# fallback-alarm delivery) against the locked android-17.0.0_r2 upstream
# commit. This checks patch application, the resulting Git tree hash and
# patch-series/diff SHA-256 without requiring the remote AOSP/Soong build
# server (B8).
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
W="${PHASE2_WORK:-$ROOT/.phase2-work}"
CACHE="${ANDLINK_AOSP_CACHE:-$W/aosp-cache}"
REPO="$CACHE/frameworks-base"
URL="https://android.googlesource.com/platform/frameworks/base"
TAG="android-17.0.0_r2"
COMMIT="008444ab4b0b846a884dcbe6de97d8d5cd4e7451"
EXPECTED_TREE="f08a6e9ebb0ef61503f01dff95f227ebdcfc1b20"
EXPECTED_SERIES_SHA="cc0518f4c5273451d57b26a1038c54fb2e5bd356514356bf1d4759e0dacd90e5"
EXPECTED_DIFF_SHA="8cc3d11b82ab9218c12a05480d8b4dd04908b8b100ed4e597ff2ee9425783722"
PATCH_DIR="$ROOT/android/patches/frameworks-base"
FILES=(
  apex/jobscheduler/service/java/com/android/server/alarm/AlarmManagerService.java
  services/core/java/com/android/server/dreams/DreamManagerService.java
  services/core/java/com/android/server/dreams/DreamPolicyState.java
  services/core/java/com/android/server/power/PowerManagerDreamPolicy.java
)

if [ ! -d "$REPO/.git" ] || [ "$(git -C "$REPO" rev-parse HEAD 2>/dev/null || true)" != "$COMMIT" ]; then
  rm -rf "$REPO"
  mkdir -p "$REPO"
  git -C "$REPO" init -q
  git -C "$REPO" remote add origin "$URL"
  GIT_TERMINAL_PROMPT=0 git -C "$REPO" fetch -q --filter=blob:none --depth 1 origin "refs/tags/$TAG"
  got="$(git -C "$REPO" rev-parse 'FETCH_HEAD^{commit}')"
  if [ "$got" != "$COMMIT" ]; then
    echo "validate-frameworks-base-patch: $TAG peeled to $got, expected $COMMIT" >&2
    exit 1
  fi
  git -C "$REPO" update-ref --no-deref HEAD "$COMMIT"
fi

PATCH_SHA="$(cat "$PATCH_DIR"/*.patch | sha256sum | cut -d' ' -f1)"
if [ "$PATCH_SHA" != "$EXPECTED_SERIES_SHA" ]; then
  echo "validate-frameworks-base-patch: series sha256 $PATCH_SHA != $EXPECTED_SERIES_SHA" >&2
  exit 1
fi

cleanup() {
  git -C "$REPO" -c core.fsmonitor=false checkout -q HEAD -- "${FILES[@]}" 2>/dev/null || true
}
trap cleanup EXIT
cleanup
git -C "$REPO" -c core.fsmonitor=false checkout -q HEAD -- "${FILES[@]}"
for p in "$PATCH_DIR"/*.patch; do
  git -C "$REPO" apply --check "$p"
  git -C "$REPO" apply "$p"
done
PATCHED_DIFF_SHA="$(git -C "$REPO" diff --binary -- "${FILES[@]}" | sha256sum | cut -d' ' -f1)"
PATCHED_TREE="$(python3 - "$REPO" "${FILES[@]}" <<'PY'
import hashlib, os, subprocess, sys
repo = sys.argv[1]
files = sys.argv[2:]
out = subprocess.check_output(["git", "-C", repo, "ls-tree", "-r", "-z", "HEAD"])
entries = {}
for rec in out.split(b"\0"):
    if not rec:
        continue
    meta, path = rec.split(b"\t", 1)
    mode, _typ, sha = meta.split(b" ")
    entries[path] = (mode.decode(), sha.decode())
for f in files:
    sha = subprocess.check_output(["git", "-C", repo, "hash-object", os.path.join(repo, f)]).decode().strip()
    entries[f.encode()] = (entries[f.encode()][0], sha)

def tree_hash(mapping):
    root = {}
    for path, (mode, sha) in mapping.items():
        node = root
        parts = path.split(b"/")
        for part in parts[:-1]:
            node = node.setdefault(part, {})
        node[parts[-1]] = (mode, sha)
    def encode(node):
        items = []
        for name, val in node.items():
            if isinstance(val, dict):
                items.append((name + b"/", "40000", name, bytes.fromhex(encode(val))))
            else:
                mode, sha = val
                items.append((name, mode, name, bytes.fromhex(sha)))
        items.sort(key=lambda x: x[0])
        data = b"".join(mode.encode() + b" " + name + b"\0" + raw for _, mode, name, raw in items)
        return hashlib.sha1(b"tree " + str(len(data)).encode() + b"\0" + data).hexdigest()
    return encode(root)
print(tree_hash(entries))
PY
)"

if [ "$PATCHED_TREE" != "$EXPECTED_TREE" ]; then
  echo "validate-frameworks-base-patch: patched tree $PATCHED_TREE != $EXPECTED_TREE" >&2
  exit 1
fi
if [ "$PATCHED_DIFF_SHA" != "$EXPECTED_DIFF_SHA" ]; then
  echo "validate-frameworks-base-patch: patched diff sha256 $PATCHED_DIFF_SHA != $EXPECTED_DIFF_SHA" >&2
  exit 1
fi
cleanup
trap - EXIT
echo "upstream_commit: $COMMIT"
echo "patched_tree: $PATCHED_TREE"
echo "patch_series_sha256: $PATCH_SHA"
echo "patched_diff_sha256: $PATCHED_DIFF_SHA"
