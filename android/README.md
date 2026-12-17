# Android source management

Production Android components must come from a pinned Android 17 source tree.
The baseline is `android-17.0.0_r2` with AOSP manifest commit
`4d72de2fe043005a7b716283d562c4211bd9f02c`, recorded in
`upstream.lock.toml`.

Current status:

- One minimal production fork is pinned and validated locally:
  `frameworks/native` `cmds/servicemanager` for the B2/B3 non-SELinux
  bootstrap, with three ordered patches under
  `android/patches/frameworks-native/`. `scripts/phase2/build-servicemanager.sh`
  fetches the locked upstream commits, applies the series, verifies the
  resulting tree hash, builds against the dev payload libs (dev-only, B8) and
  records patch/binary SHA-256 provenance. No remote fork URL/revision exists
  yet because no remote is configured; that publication remains part of B8.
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

`[[projects]]` entries record validated forks. The current entry for
`frameworks/native` contains the upstream URL/commit, the ordered patch
files, the expected patched Git tree hash and the patch-series/diff SHA-256.
Because this workspace has no remote Git host, `fork` and `fork_revision`
mark the series as unpublished; publishing it and replacing those fields with
the fork URL and 40-hex fork commit is required when the remote build/CI
infrastructure is provisioned (B8).
