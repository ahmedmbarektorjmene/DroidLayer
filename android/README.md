# Android source management

Production Android components must come from a pinned Android 17 source tree.
The baseline is `android-17.0.0_r2` with AOSP manifest commit
`4d72de2fe043005a7b716283d562c4211bd9f02c`, recorded in
`upstream.lock.toml`.

Current Milestone 1 status:

- No production forks or patches are pinned yet. Milestone 1 uses the genuine
  Android 17 binaries from the official SDK system image payload (provenance
  `CE2A.260420.051.A3`) only to exercise the host runtime foundation.
  This is a development verification baseline, not a reproducible release
  source (blocker B8).
- The upstream source pin is recorded for contract/reference; the host cannot
  build AOSP, so no pinned-source artifacts exist yet.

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

## Expected lock additions (not yet populated)

When a blocker requires a fork, add an entry like:

    [[projects]]
    name = "frameworks/native"
    upstream = "https://android.googlesource.com/platform/frameworks/native"
    upstream_commit = "<locked 40-hex commit from android-17.0.0_r2>"
    fork = "<fork URL>"
    fork_revision = "<locked 40-hex commit>"
    patches = ["android/patches/frameworks-native/0001-....patch"]

No `[[projects]]` entries are present today because no fork has been validated
or justified.
