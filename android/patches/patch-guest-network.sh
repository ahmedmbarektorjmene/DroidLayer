#!/usr/bin/env bash
# Apply the deterministic host-network compatibility patches to a prepared
# Android bundle.  The guest runs in the host network namespace without
# CAP_NET_ADMIN or BPF, so netd's privileged initializers, firewall marking,
# and DNS UID blocking are disabled while the genuine Android services,
# resolver, and ConnectivityService remain in use.
#
# Every edit is checked against the exact upstream bytes at the pinned
# android-17.0.0_r2 payload offsets.  The script is idempotent: already
# patched bytes are accepted, unexpected bytes abort without writing.
set -Eeuo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd -P)"
BUNDLE="${DROIDLAYER_OVERLAY_BUNDLE:-${PHASE2_OVERLAY_BUNDLE:-$REPO_ROOT/.phase2-work/overlay-bundle}}"

usage() {
  cat <<'EOF'
usage: android/patches/patch-guest-network.sh [OPTIONS] [BUNDLE_DIR]

Arguments:
  BUNDLE_DIR         Bundle root to patch in place
                     (default: .phase2-work/overlay-bundle)

Options:
  --bundle DIR       Bundle root to patch in place
  -h, --help         Show this help

Environment overrides: DROIDLAYER_OVERLAY_BUNDLE, PHASE2_OVERLAY_BUNDLE.
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle)
      [ "$#" -ge 2 ] || { echo "patch-guest-network: --bundle requires a value" >&2; exit 2; }
      BUNDLE="$2"
      shift 2
      ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "patch-guest-network: unknown option $1 (try --help)" >&2; exit 2 ;;
    *) BUNDLE="$1"; shift ;;
  esac
done

[ -d "$BUNDLE" ] || { echo "patch-guest-network: bundle not found: $BUNDLE" >&2; exit 1; }

python3 - "$BUNDLE" <<'PY'
import hashlib
import os
import stat
import struct
import sys
import zipfile
import zlib
from pathlib import Path

out = Path(sys.argv[1])

# (file, [(offset, old_bytes, new_bytes, description)])
patches = (
    (
        "system/bin/netd",
        [
            (0x552B0, bytes.fromhex("554889e5"), bytes.fromhex("31c0c390"),
             "netd skip privileged iptables startup in host network namespace"),
            (0x5B4D0,
             bytes.fromhex("554889e54156534889fb31ff"),
             bytes.fromhex("31c0c3") + bytes.fromhex("90") * 9,
             "netd skip spawning persistent iptables-restore children"),
            (0x5B970,
             bytes.fromhex("554889e54157415641554154534883ec38"),
             bytes.fromhex("31c0c3") + bytes.fromhex("90") * 14,
             "netd skip privileged iptables-restore commands in host network namespace"),
            (0x555D4, bytes.fromhex("0f851e010000"), bytes.fromhex("909090909090"),
             "netd controller-init exit branch 1"),
            (0x555F3, bytes.fromhex("0f851e010000"), bytes.fromhex("909090909090"),
             "netd controller-init exit branch 2"),
            (0x55640, bytes.fromhex("0f85fc000000"), bytes.fromhex("909090909090"),
             "netd controller-init exit branch 3"),
            (0x5568F, bytes.fromhex("0f85d8000000"), bytes.fromhex("909090909090"),
             "netd controller-init exit branch 4"),
            (0x24751, bytes.fromhex("0f84e4060000"), bytes.fromhex("909090909090"),
             "FwmarkServer optional SO_MARK getsockopt failure"),
            (0x24E39, bytes.fromhex("750b"), bytes.fromhex("eb0b"),
             "FwmarkServer SO_MARK setsockopt failure"),
        ],
    ),
    (
        "apex/com.android.tethering/lib64/libnetd_updatable.so",
        [
            (0x155B0, bytes.fromhex("554889"), bytes.fromhex("31c0c3"),
             "libnetd_updatable_init without BPF"),
        ],
    ),
    (
        "apex/com.android.tethering/lib64/libnetd_resolv.so",
        [
            (0x1BFDB4, bytes.fromhex("756d"), bytes.fromhex("9090"),
             "DnsProxyListener missing-BPF abort branch"),
            (0x19E2E4, bytes.fromhex("85c0"), bytes.fromhex("31c0"),
             "resolv SO_MARK setsockopt in DoH probe"),
            (0x1B59B6, bytes.fromhex("85c0"), bytes.fromhex("31c0"),
             "resolv SO_MARK setsockopt in DNS query 1"),
            (0x1B9676, bytes.fromhex("85c0"), bytes.fromhex("31c0"),
             "resolv SO_MARK setsockopt in DNS query 2"),
            (0x1DB071, bytes.fromhex("85c0"), bytes.fromhex("31c0"),
             "resolv SO_MARK setsockopt in DoH connection"),
            (0x1DD52A, bytes.fromhex("85c0"), bytes.fromhex("31c0"),
             "resolv SO_MARK setsockopt in DNS probe"),
            (0x2052F0, bytes.fromhex("554889"), bytes.fromhex("31c0c3"),
             "ADnsHelper_isUidNetworkingBlocked without BPF"),
        ],
    ),
    (
        "apex/com.android.tethering/lib64/libservice-connectivity.so",
        [
            (0x87B0, bytes.fromhex("554889"), bytes.fromhex("31c0c3"),
             "NetworkStats BPF detail helper"),
            (0x8840, bytes.fromhex("554889"), bytes.fromhex("31c0c3"),
             "NetworkStats BPF device helper"),
            (0xBB17, bytes.fromhex("0f8416010000"), bytes.fromhex("909090909090"),
             "ClatCoordinator required-file abort branch"),
            (0xEF5A, bytes.fromhex("7527"), bytes.fromhex("9090"),
             "LocalNetEventHandler error branch"),
            (0x120DB, bytes.fromhex("4a"), bytes.fromhex("89"),
             "LoopbackEventHandler abort redirect"),
            (0x12268, bytes.fromhex("cccccccccccccccc"),
             bytes.fromhex("31c0e9aaffffffcc"),
             "LoopbackEventHandler abort cleanup path"),
            (0xA025, bytes.fromhex("e806ac0000"), bytes.fromhex("9090909090"),
             "NetworkStats nativeRegisterIface without BPF"),
        ],
    ),
    (
        "system/lib64/libbinder.so",
        [
            (0xB8260, bytes.fromhex("55"), bytes.fromhex("c3"),
             "BBinder::setRequestingSid without SELinux"),
        ],
    ),
)

for rel, edits in patches:
    path = out / rel
    if not path.is_file():
        raise SystemExit(f"patch-guest-network: missing {rel} in {out}")
    data = path.read_bytes()
    mode = stat.S_IMODE(path.stat().st_mode)
    changed = False
    for off, old, new, label in edits:
        if len(old) != len(new):
            raise SystemExit(f"patch-guest-network: internal width mismatch for {label}")
        current = data[off : off + len(old)]
        if current == old:
            data = data[:off] + new + data[off + len(old) :]
            changed = True
        elif current == new:
            continue
        else:
            raise SystemExit(
                f"patch-guest-network: unexpected bytes for {label} at "
                f"{off:#x} in {rel}: {current.hex()}"
            )
        print(f"patch-guest-network: patched {label} in {rel}")
    if changed:
        tmp = path.with_name(f".{path.name}.network.tmp")
        tmp.write_bytes(data)
        tmp.chmod(mode)
        os.replace(tmp, path)

# ConnectivityService expects the netd local-network BPF ring buffer. Without
# BPF the JNI getter returns null and LocalNetEventListener.start() throws,
# which fails the ConnectivityService systemReady phase. Make start() a no-op
# by replacing its method body (keeping the DEX code item size unchanged):
# nop-pad the body and leave the original trailing return-void.
jar_rel = "apex/com.android.tethering/javalib/service-connectivity.jar"
jar_path = out / jar_rel
if not jar_path.is_file():
    raise SystemExit(f"patch-guest-network: missing {jar_rel} in {out}")


def zip_entry_needs_alignment(path, infos):
    data = path.read_bytes()
    for info in infos:
        if info.compress_type != zipfile.ZIP_STORED:
            continue
        off = info.header_offset
        if off + 30 > len(data) or data[off : off + 4] != b"PK\x03\x04":
            return True
        name_len = struct.unpack_from("<H", data, off + 26)[0]
        extra_len = struct.unpack_from("<H", data, off + 28)[0]
        data_off = off + 30 + name_len + extra_len
        align = 4096 if info.filename.endswith(".so") else 4
        if data_off % align != 0:
            return True
    return False

def write_aligned_zip(path, infos, entries, suffix):
    mode = stat.S_IMODE(path.stat().st_mode)
    tmp = path.with_name(f".{path.name}.{suffix}.tmp")
    with zipfile.ZipFile(tmp, "w") as target:
        for info in infos:
            out_info = zipfile.ZipInfo(info.filename, info.date_time)
            out_info.compress_type = info.compress_type
            out_info.comment = info.comment
            out_info.extra = info.extra
            out_info.create_system = info.create_system
            out_info.external_attr = info.external_attr
            out_info.internal_attr = info.internal_attr
            out_info.flag_bits = info.flag_bits
            if info.compress_type == zipfile.ZIP_STORED:
                align = 4096 if info.filename.endswith(".so") else 4
                name_len = len(info.filename.encode("utf-8"))
                pad = (-(target.fp.tell() + 30 + name_len + len(info.extra))) % align
                out_info.extra = info.extra + b"\0" * pad
            target.writestr(out_info, entries[info.filename])
    tmp.chmod(mode)
    os.replace(tmp, path)

TARGET_TYPE = (
    "Landroid/net/connectivity/com/android/server/connectivity/"
    "LocalNetEventListener;"
)

def patch_local_net_listener(dex: bytes) -> bytes:
    def u32(off):
        return struct.unpack_from("<I", dex, off)[0]

    def uleb(off):
        value = 0
        shift = 0
        while True:
            byte = dex[off]
            off += 1
            value |= (byte & 0x7F) << shift
            if not (byte & 0x80):
                return value, off
            shift += 7

    string_ids_off = u32(0x3C)
    type_ids_off = u32(0x44)
    method_ids_off = u32(0x5C)
    class_defs_size = u32(0x60)
    class_defs_off = u32(0x64)

    def string(idx):
        off = u32(string_ids_off + idx * 4)
        _, off = uleb(off)
        end = dex.index(0, off)
        return dex[off:end].decode("utf-8")

    def type_name(idx):
        return string(u32(type_ids_off + idx * 4))

    code_off = None
    for i in range(class_defs_size):
        off = class_defs_off + i * 32
        if type_name(u32(off)) != TARGET_TYPE:
            continue
        pos = u32(off + 24)
        static_fields, pos = uleb(pos)
        instance_fields, pos = uleb(pos)
        direct_methods, pos = uleb(pos)
        virtual_methods, pos = uleb(pos)
        for _ in range(static_fields + instance_fields):
            _, pos = uleb(pos)
            _, pos = uleb(pos)
        for count in (direct_methods, virtual_methods):
            method_idx = 0
            for _ in range(count):
                diff, pos = uleb(pos)
                method_idx += diff
                _, pos = uleb(pos)
                candidate_code, pos = uleb(pos)
                method_off = method_ids_off + method_idx * 8
                if string(u32(method_off + 4)) == "start":
                    code_off = candidate_code
        break
    if code_off is None or code_off == 0:
        raise SystemExit(
            "patch-guest-network: LocalNetEventListener.start not found in "
            "service-connectivity.jar"
        )

    insns_size = u32(code_off + 12)
    insns_off = code_off + 16
    if insns_size < 1:
        raise SystemExit(
            "patch-guest-network: empty LocalNetEventListener.start bytecode"
        )
    current = dex[insns_off : insns_off + insns_size * 2]
    patched = (b"\x00\x00" * (insns_size - 1)) + b"\x0e\x00"
    if current == patched:
        result = dex
    else:
        original_head = bytes.fromhex("5540fe09380003000e00")
        if (
            len(current) != insns_size * 2
            or current[: len(original_head)] != original_head
            or current[-2:] != b"\x0e\x00"
        ):
            raise SystemExit(
                "patch-guest-network: unexpected LocalNetEventListener.start "
                "bytecode: " + current[:16].hex()
            )
        result = dex[:insns_off] + patched + dex[insns_off + insns_size * 2 :]
    if len(result) < 32 or result[:4] != b"dex\n":
        raise SystemExit(
            "patch-guest-network: unexpected DEX header in service-connectivity.jar"
        )
    signature = hashlib.sha1(result[32:]).digest()
    updated = result[:12] + signature + result[32:]
    checksum = zlib.adler32(updated[12:]) & 0xFFFFFFFF
    header = updated[:8] + struct.pack("<I", checksum)
    return header + updated[12:]

with zipfile.ZipFile(jar_path) as source:
    infos = source.infolist()
    entries = {info.filename: source.read(info.filename) for info in infos}
if "classes.dex" not in entries:
    raise SystemExit(
        f"patch-guest-network: classes.dex missing from {jar_rel}"
    )
original_dex = entries["classes.dex"]
patched_dex = patch_local_net_listener(original_dex)
if patched_dex != original_dex or zip_entry_needs_alignment(jar_path, infos):
    entries["classes.dex"] = patched_dex
    write_aligned_zip(jar_path, infos, entries, "network")
    if patched_dex != original_dex:
        print(
            "patch-guest-network: disabled BPF LocalNetEventListener.start in "
            + jar_rel
        )
    else:
        print("patch-guest-network: aligned stored entries in " + jar_rel)
PY

# Without BPF, the framework firewall/data-saver maps have no entries. Some
# BpfNetMapsUtils methods dereference the missing values and crash the network
# stack process during validated-state polling. Make those read-only fallbacks
# report "not blocked" and "data saver disabled" instead of throwing NPEs.
python3 - "$BUNDLE" <<'PY'
import hashlib
import os
import stat
import struct
import sys
import zipfile
import zlib
from pathlib import Path

out = Path(sys.argv[1])
jar_rel = "apex/com.android.tethering/javalib/framework-connectivity.jar"
jar_path = out / jar_rel
if not jar_path.is_file():
    raise SystemExit(f"patch-guest-network: missing {jar_rel} in {out}")


def zip_entry_needs_alignment(path, infos):
    data = path.read_bytes()
    for info in infos:
        if info.compress_type != zipfile.ZIP_STORED:
            continue
        off = info.header_offset
        if off + 30 > len(data) or data[off : off + 4] != b"PK\x03\x04":
            return True
        name_len = struct.unpack_from("<H", data, off + 26)[0]
        extra_len = struct.unpack_from("<H", data, off + 28)[0]
        data_off = off + 30 + name_len + extra_len
        align = 4096 if info.filename.endswith(".so") else 4
        if data_off % align != 0:
            return True
    return False

def write_aligned_zip(path, infos, entries, suffix):
    mode = stat.S_IMODE(path.stat().st_mode)
    tmp = path.with_name(f".{path.name}.{suffix}.tmp")
    with zipfile.ZipFile(tmp, "w") as target:
        for info in infos:
            out_info = zipfile.ZipInfo(info.filename, info.date_time)
            out_info.compress_type = info.compress_type
            out_info.comment = info.comment
            out_info.extra = info.extra
            out_info.create_system = info.create_system
            out_info.external_attr = info.external_attr
            out_info.internal_attr = info.internal_attr
            out_info.flag_bits = info.flag_bits
            if info.compress_type == zipfile.ZIP_STORED:
                align = 4096 if info.filename.endswith(".so") else 4
                name_len = len(info.filename.encode("utf-8"))
                pad = (-(target.fp.tell() + 30 + name_len + len(info.extra))) % align
                out_info.extra = info.extra + b"\0" * pad
            target.writestr(out_info, entries[info.filename])
    tmp.chmod(mode)
    os.replace(tmp, path)

TARGET_TYPE = (
    "Landroid/net/connectivity/android/net/BpfNetMapsUtils;"
)
# method name -> (original instruction count, original head bytes)
TARGET_METHODS = {
    "getUidNetworkingBlockedReasons": (
        207,
        bytes.fromhex("160000007701ef2310000a0213031027"),
    ),
    "getDataSaverEnabled": (
        53,
        bytes.fromhex("12101a019c277110060b010062011d05"),
    ),
}

def patch_bpf_utils(dex: bytes) -> bytes:
    def u32(off):
        return struct.unpack_from("<I", dex, off)[0]

    def uleb(off):
        value = 0
        shift = 0
        while True:
            byte = dex[off]
            off += 1
            value |= (byte & 0x7F) << shift
            if not (byte & 0x80):
                return value, off
            shift += 7

    string_ids_off = u32(0x3C)
    type_ids_off = u32(0x44)
    method_ids_off = u32(0x5C)
    class_defs_size = u32(0x60)
    class_defs_off = u32(0x64)

    def string(idx):
        off = u32(string_ids_off + idx * 4)
        _, off = uleb(off)
        end = dex.index(0, off)
        return dex[off:end].decode("utf-8")

    def type_name(idx):
        return string(u32(type_ids_off + idx * 4))

    code_items = {}
    for i in range(class_defs_size):
        off = class_defs_off + i * 32
        if type_name(u32(off)) != TARGET_TYPE:
            continue
        pos = u32(off + 24)
        static_fields, pos = uleb(pos)
        instance_fields, pos = uleb(pos)
        direct_methods, pos = uleb(pos)
        virtual_methods, pos = uleb(pos)
        for _ in range(static_fields + instance_fields):
            _, pos = uleb(pos)
            _, pos = uleb(pos)
        for count in (direct_methods, virtual_methods):
            method_idx = 0
            for _ in range(count):
                diff, pos = uleb(pos)
                method_idx += diff
                _, pos = uleb(pos)
                candidate_code, pos = uleb(pos)
                method_off = method_ids_off + method_idx * 8
                name = string(u32(method_off + 4))
                if name in TARGET_METHODS and candidate_code:
                    code_items[name] = candidate_code
        break

    missing = set(TARGET_METHODS) - set(code_items)
    if missing:
        raise SystemExit(
            "patch-guest-network: BpfNetMapsUtils methods not found: "
            + ", ".join(sorted(missing))
        )

    result = bytearray(dex)
    for name, (expected_insns, original_head) in TARGET_METHODS.items():
        code_off = code_items[name]
        insns_size = u32(code_off + 12)
        insns_off = code_off + 16
        current = bytearray(result[insns_off : insns_off + insns_size * 2])
        # nop-padding followed by const/4 v0, 0; return v0
        patched = bytearray(
            b"\x00\x00" * (insns_size - 2) + b"\x12\x00\x0f\x00"
        )
        if current == patched:
            continue
        if insns_size != expected_insns or bytes(current[: len(original_head)]) != original_head:
            raise SystemExit(
                "patch-guest-network: unexpected BpfNetMapsUtils." + name
                + " bytecode: " + bytes(current[:16]).hex()
            )
        result[insns_off : insns_off + insns_size * 2] = patched

    if len(result) < 32 or bytes(result[:4]) != b"dex\n":
        raise SystemExit(
            "patch-guest-network: unexpected DEX header in framework-connectivity.jar"
        )
    signature = hashlib.sha1(bytes(result[32:])).digest()
    updated = bytes(result[:12]) + signature + bytes(result[32:])
    checksum = zlib.adler32(updated[12:]) & 0xFFFFFFFF
    header = updated[:8] + struct.pack("<I", checksum)
    return header + updated[12:]

with zipfile.ZipFile(jar_path) as source:
    infos = source.infolist()
    entries = {info.filename: source.read(info.filename) for info in infos}
if "classes.dex" not in entries:
    raise SystemExit(
        f"patch-guest-network: classes.dex missing from {jar_rel}"
    )
original_dex = entries["classes.dex"]
patched_dex = patch_bpf_utils(original_dex)
if patched_dex != original_dex or zip_entry_needs_alignment(jar_path, infos):
    entries["classes.dex"] = patched_dex
    write_aligned_zip(jar_path, infos, entries, "network")
    if patched_dex != original_dex:
        print(
            "patch-guest-network: disabled BPF firewall fallbacks in "
            + jar_rel
        )
    else:
        print("patch-guest-network: aligned stored entries in " + jar_rel)
PY
echo "patch-guest-network: ready at $BUNDLE"
