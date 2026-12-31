---
name: gortex-droidlayer-runtime-src-2-dirs-debug
description: "Work in the droidlayer-runtime/src +2 dirs · Debug area — 193 symbols across 8 files (76% cohesion)"
---

# droidlayer-runtime/src +2 dirs · Debug

193 symbols | 8 files | 76% cohesion

## When to Use

Use this skill when working on files in:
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
| `android/gpu/forward/vulkan/src/rt.rs` | Eq, PartialEq |
| `crates/droidlayer-runtime/src/apk.rs` | native_abis, sha256, package_name, version_name, application_icon, ... |
| `crates/droidlayer-runtime/src/bundle.rs` | source_tag, android_version, provenance, BundleManifest, schema, ... |
| `crates/droidlayer-runtime/src/config.rs` | allocator_socket_path, enabled, gpu_socket_path, App, restart, ... |
| `crates/droidlayer-runtime/src/control.rs` | data_dir, logs_dir, state, state, config_path, ... |
| `crates/droidlayer-runtime/src/idmap.rs` | out |
| `crates/droidlayer-runtime/src/network.rs` | interfaces, up, text, HostRoute, parses_resolv_conf_servers_and_search, ... |
| `crates/droidlayer-sandbox/src/lib.rs` | message, guest_path, GraphicSocketBind, IdMapEntry, apex, ... |

## Connected Communities

- **droidlayer-runtime/src +5 dirs** (3 cross-edges)
- **droidlayer-cli/src +2 dirs** (2 cross-edges)
- **droidlayer-runtime/src · read_interfaces** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-729")
explore(operation:"context", task:"understand droidlayer-runtime/src +2 dirs · Debug", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
