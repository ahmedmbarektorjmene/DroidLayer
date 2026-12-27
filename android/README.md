# Android source management

Production Android components must come from a pinned Android 17 source tree.
The baseline is `android-17.0.0_r2` with AOSP manifest commit
`4d72de2fe043005a7b716283d562c4211bd9f02c`, recorded in
`upstream.lock.toml`.

Current status:

- Seven minimal production forks are pinned for the B2/B3 non-SELinux
  bootstrap, B1 SwiftShader graphics path, the desktop screensaver removal and
  host-namespace networking:
  - `frameworks/native` `cmds/servicemanager` plus a host-network
    `BBinder::setRequestingSid` bypass without SELinux, with four ordered
    patches under `android/patches/frameworks-native/`; built by
    `scripts/phase2/build-servicemanager.sh`.
  - `system/hwservicemanager`, with one ordered patch under
    `android/patches/system-hwservicemanager/`; built by
    `scripts/phase2/build-hwservicemanager.sh`.
  - `external/swiftshader`, with one ordered patch under
    `android/patches/external-swiftshader/`; built by
    `scripts/phase2/build-swiftshader.sh` (Bionic x86_64 Vulkan ICD
    `vulkan.pastel.so`).
  - `frameworks/base`, with five ordered patches under
    `android/patches/frameworks-base/`: screensaver removal (dream policy and
    non-doze dream starts) while retaining doze support, fallback-alarm
    delivery through `DeliveryTracker` so standalone/listener alarms do not
    crash `system_server` when `/dev/alarm` is absent, deriving the internal
    display logical density from the active composer display mode so the UI
    scales with Wayland window resizes, permanently hiding the status and
    navigation bars so desktop app windows use the full Wayland client area,
    and skipping the absent SystemUI/ImageWallpaper boot-completion wait.
    Patch application and
    the resulting Git tree hash are verified against the locked upstream commit;
    the binary
    framework build requires the remote AOSP/Soong build server (B8). The dev
    payload keeps the screen awake via display settings and stages the
    equivalent patched `services.jar` dex until that production bundle is
    available.
  - `system/netd`, with two ordered patches under
    `android/patches/system-netd/`: keep booting without privileged iptables,
    route, bandwidth or XFRM controller setup, skip spawning `iptables-restore`
    children, and ignore disallowed `SO_MARK` operations in the shared host
    network namespace.
  - `packages/modules/DnsResolver`, with one ordered patch under
    `android/patches/packages-modules-DnsResolver/`: continue without BPF DNS
    UID blocking and ignore disallowed `SO_MARK` marking on DNS/DoH sockets.
  - `packages/modules/Connectivity`, with one ordered patch under
    `android/patches/connectivity/`: disable BPF-backed netd/updatable/DNS
    helper setup, network stats, CLAT permission abort, local-net event polling
    and loopback ringbuf abort paths while preserving genuine ConnectivityService
    and NetworkAgent validation.
  The locally built scripts fetch the locked upstream commits, apply the
  series, verify the resulting tree hash, build against the dev payload libs
  with a locally built host `hidl-gen` where needed (dev-only, B8) and record
  patch/binary SHA-256 provenance. No remote fork URL/revision exists yet
  because no remote is configured; that publication remains part of B8.
- Milestone 1 and the B2/B3 servicemanager probe currently use the genuine
  Android 17 binaries from the official SDK system image payload (provenance
  `CE2A.260420.051.A3`) as the development baseline. This is not a
  reproducible release source (blocker B8).

## Fork and patch policy

1. Fork only the minimal AOSP projects required to resolve a documented blocker
   or platform adaptation (for example graphics B1, Binder secctx B3, init B4,
   or cgroup B5). Do not mirror all 1,089 manifest projects.
2. Every fork records its upstream URL and pinned upstream commit in
   `upstream.lock.toml`, and keeps its delta as small, ordered patches under
   `android/patches/<project>/` (one logical change per patch, provenance and
   rationale in the commit message).
3. Patches must be reproducible: a clean checkout of the locked upstream commit
   plus the ordered patch series yields the fork revision byte-for-byte. No
   floating branches, no generated binaries in source forks, no undocumented
   local edits.
4. AOSP components remain in their upstream languages. Project-owned Rust code
   in the Android domain (for example the guest bridge/sandbox library later)
   lives in this repo and is built with AOSP's toolchain for Bionic, not with
   the host glibc toolchain.
5. Source sync/patch application tooling is planned as part of the AOSP CLI
   work package; the lock file and patch-series layout are the contract it will
   consume. Until that tooling exists, forks must not be invented ad hoc.

## Lock entries

`[[projects]]` entries record validated forks. The seven current entries
(`frameworks/native`, `system/hwservicemanager`, `external/swiftshader`,
`frameworks/base`, `system/netd`, `packages/modules/DnsResolver` and
`packages/modules/Connectivity`) contain the upstream URL/commit, the ordered patch files,
the expected patched Git tree hash and the patch-series/diff SHA-256.
`[helper_sources]` records pinned upstream commits fetched only for headers,
generated HIDL interfaces or the local dev-only `hidl-gen` build; they are not
forks.
Because this workspace has no remote Git host, `fork` and `fork_revision`
mark the series as unpublished; publishing it and replacing those fields with
the fork URL and 40-hex fork commit is required when the remote build/CI
infrastructure is provisioned (B8).
