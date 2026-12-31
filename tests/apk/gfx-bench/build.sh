#!/usr/bin/env bash
# Build the graphics benchmark APK under tests/apk/gfx-bench.
# Requires an Android SDK (platform android-37.0, build-tools 37.0.0) and a JDK
# (proto-managed temurin JDK from the repo .prototools file is preferred).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
SRC="${ROOT}/tests/apk/gfx-bench"
WORK="${PHASE2_WORK:-${ROOT}/.phase2-work}/gfx-bench"
SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-/opt/android-sdk}}"

find_build_tools() {
  local dir
  for dir in "$HOME/.proto/bin"; do
    if [ -x "${dir}/aapt2" ] && [ -x "${dir}/d8" ] && [ -x "${dir}/apksigner" ] && [ -x "${dir}/zipalign" ]; then
      echo "${dir}"
      return 0
    fi
  done
  for dir in "${SDK}/build-tools/37.0.0" "${SDK}/build-tools/37.0"; do
    if [ -x "${dir}/aapt2" ]; then
      echo "${dir}"
      return 0
    fi
  done
  return 1
}

find_platform_jar() {
  local candidate
  for candidate in "$HOME/.proto/bin/android-platform" "$(command -v android-platform 2>/dev/null || true)"; do
    if [ -n "${candidate}" ] && [ -e "${candidate}" ]; then
      readlink -f "${candidate}"
      return 0
    fi
  done
  if [ -f "${SDK}/platforms/android-37.0/android.jar" ]; then
    echo "${SDK}/platforms/android-37.0/android.jar"
    return 0
  fi
  return 1
}

BT="$(find_build_tools)" || { echo "error: build-tools 37 not found; run 'proto install'" >&2; exit 1; }
PLATFORM_JAR="$(find_platform_jar)" || { echo "error: platform android-37.0 not found; run 'proto install'" >&2; exit 1; }
OUT="${WORK}/out"

find_jdk() {
  if [ -n "${JAVA_HOME:-}" ] && [ -x "${JAVA_HOME}/bin/javac" ]; then
    echo "${JAVA_HOME}"
    return
  fi
  local proto="${HOME}/.proto/bin/proto"
  if [ -x "${proto}" ] && [ -f "${ROOT}/.prototools" ]; then
    local bin
    bin="$("${proto}" bin jdk 2>/dev/null | sed -n 's/.*"message":"\([^"]*\)".*/\1/p' | tail -1 || true)"
    if [ -n "${bin}" ] && [ -x "${bin}" ]; then
      dirname "$(dirname "${bin}")"
      return
    fi
  fi
  if command -v javac >/dev/null 2>&1; then
    dirname "$(readlink -f "$(command -v javac)")"
    return
  fi
  echo "error: no javac found (install jdk via proto)" >&2
  exit 1
}

JDK="$(find_jdk)"
JAVAC="${JDK}/bin/javac"
KEYTOOL="${JDK}/bin/keytool"

for tool in "${BT}/aapt2" "${BT}/d8" "${BT}/zipalign" "${BT}/apksigner"; do
  [ -x "${tool}" ] || { echo "error: missing ${tool}" >&2; exit 1; }
done
[ -f "${PLATFORM_JAR}" ] || { echo "error: missing ${PLATFORM_JAR}" >&2; exit 1; }

rm -rf "${OUT}"
mkdir -p "${OUT}/classes" "${OUT}/dex" "${OUT}/gen"

echo "== aapt2 link =="
"${BT}/aapt2" link \
  -o "${OUT}/resources.apk" \
  -I "${PLATFORM_JAR}" \
  --manifest "${SRC}/AndroidManifest.xml" \
  --java "${OUT}/gen" \
  --min-sdk-version 28 \
  --target-sdk-version 37

echo "== javac =="
SOURCES=()
while IFS= read -r -d '' f; do SOURCES+=("${f}"); done < <(find "${SRC}/src" -name '*.java' -print0)
"${JAVAC}" -source 8 -target 8 -Xlint:-options -encoding UTF-8 \
  -classpath "${PLATFORM_JAR}" -d "${OUT}/classes" "${SOURCES[@]}"

echo "== d8 =="
CLASSES=()
while IFS= read -r -d '' f; do CLASSES+=("${f}"); done < <(find "${OUT}/classes" -name '*.class' -print0)
"${BT}/d8" --min-api 28 --lib "${PLATFORM_JAR}" --output "${OUT}/dex" "${CLASSES[@]}"

echo "== package apk =="
cp "${OUT}/resources.apk" "${OUT}/unaligned.apk"
(cd "${OUT}/dex" && zip -q -X "${OUT}/unaligned.apk" classes.dex)

echo "== zipalign =="
"${BT}/zipalign" -f 4 "${OUT}/unaligned.apk" "${OUT}/aligned.apk"

echo "== keystore and signing =="
KEYSTORE="${WORK}/gfx-bench.keystore"
if [ ! -f "${KEYSTORE}" ]; then
  "${KEYTOOL}" -genkeypair -keystore "${KEYSTORE}" -storepass android -keypass android \
    -alias gfxbench -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Gfx Bench, O=DroidLayer, C=US" >/dev/null
fi
"${BT}/apksigner" sign --ks "${KEYSTORE}" --ks-pass pass:android --key-pass pass:android \
  --ks-key-alias gfxbench --min-sdk-version 28 \
  --out "${OUT}/gfx-bench.apk" "${OUT}/aligned.apk"
"${BT}/apksigner" verify --verbose "${OUT}/gfx-bench.apk"

echo "== built =="
ls -lh "${OUT}/gfx-bench.apk"
"${BT}/aapt2" dump badging "${OUT}/gfx-bench.apk" | head -8
