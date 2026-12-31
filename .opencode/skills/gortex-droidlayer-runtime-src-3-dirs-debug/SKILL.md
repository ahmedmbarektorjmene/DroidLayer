---
name: gortex-droidlayer-runtime-src-3-dirs-debug
description: "Work in the droidlayer-runtime/src +3 dirs · Debug area — 232 symbols across 9 files (78% cohesion)"
---

# droidlayer-runtime/src +3 dirs · Debug

232 symbols | 9 files | 78% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/server/src/layouts.rs`
- `android/gpu/forward/vulkan/src/rt.rs`
- `crates/droidlayer-runtime/src/apk.rs`
- `crates/droidlayer-runtime/src/bundle.rs`
- `crates/droidlayer-runtime/src/config.rs`
- `crates/droidlayer-runtime/src/control.rs`
- `crates/droidlayer-runtime/src/idmap.rs`
- `crates/droidlayer-runtime/src/network.rs`
- `crates/droidlayer-sandbox/src/lib.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/server/src/layouts.rs` | Default |
| `android/gpu/forward/vulkan/src/rt.rs` | PartialEq, Eq |
| `crates/droidlayer-runtime/src/apk.rs` | permissions, version_name, min_sdk, Deserialize, launcher, ... |
| `crates/droidlayer-runtime/src/bundle.rs` | android_version, source_build, source_tag, BundleManifest, provenance, ... |
| `crates/droidlayer-runtime/src/config.rs` | gpu_socket_path, restart, bundle, PathsFile, System, ... |
| `crates/droidlayer-runtime/src/control.rs` | session, DaemonStatus, uid, id, StatusReport, ... |
| `crates/droidlayer-runtime/src/idmap.rs` | build_sandbox_spec, bundle, cfg |
| `crates/droidlayer-runtime/src/network.rs` | name, destination, routes, sockaddr_v4, name, ... |
| `crates/droidlayer-sandbox/src/lib.rs` | graphics_sockets, uid, socket_type, DgramPasscred, StdioMode, ... |

## Connected Communities

- **droidlayer-runtime/src +4 dirs** (7 cross-edges)
- **droidlayer-runtime/src +2 dirs** (3 cross-edges)
- **droidlayer-cli/src +1 dirs** (2 cross-edges)
- **droidlayer-runtime/src +3 dirs · close** (2 cross-edges)
- **droidlayer-runtime/src · parse_subid_file** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-744")
explore(operation:"context", task:"understand droidlayer-runtime/src +3 dirs · Debug", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
