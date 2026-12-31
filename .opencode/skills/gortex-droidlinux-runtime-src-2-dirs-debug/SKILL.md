---
name: gortex-droidlinux-runtime-src-2-dirs-debug
description: "Work in the droidlinux-runtime/src +2 dirs · Debug area — 193 symbols across 8 files (76% cohesion)"
---

# droidlinux-runtime/src +2 dirs · Debug

193 symbols | 8 files | 76% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/vulkan/src/rt.rs`
- `crates/droidlinux-runtime/src/apk.rs`
- `crates/droidlinux-runtime/src/bundle.rs`
- `crates/droidlinux-runtime/src/config.rs`
- `crates/droidlinux-runtime/src/control.rs`
- `crates/droidlinux-runtime/src/idmap.rs`
- `crates/droidlinux-runtime/src/network.rs`
- `crates/droidlinux-sandbox/src/lib.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/vulkan/src/rt.rs` | Eq, PartialEq |
| `crates/droidlinux-runtime/src/apk.rs` | native_abis, sha256, package_name, version_name, application_icon, ... |
| `crates/droidlinux-runtime/src/bundle.rs` | source_tag, android_version, provenance, BundleManifest, schema, ... |
| `crates/droidlinux-runtime/src/config.rs` | allocator_socket_path, enabled, gpu_socket_path, App, restart, ... |
| `crates/droidlinux-runtime/src/control.rs` | data_dir, logs_dir, state, state, config_path, ... |
| `crates/droidlinux-runtime/src/idmap.rs` | out |
| `crates/droidlinux-runtime/src/network.rs` | interfaces, up, text, HostRoute, parses_resolv_conf_servers_and_search, ... |
| `crates/droidlinux-sandbox/src/lib.rs` | message, guest_path, GraphicSocketBind, IdMapEntry, apex, ... |

## Connected Communities

- **droidlinux-runtime/src +5 dirs** (3 cross-edges)
- **droidlinux-cli/src +2 dirs** (2 cross-edges)
- **droidlinux-runtime/src · read_interfaces** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-729")
explore(operation:"context", task:"understand droidlinux-runtime/src +2 dirs · Debug", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
