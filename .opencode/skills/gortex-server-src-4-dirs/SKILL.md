---
name: gortex-server-src-4-dirs
description: "Work in the server/src +4 dirs area — 364 symbols across 7 files (43% cohesion)"
---

# server/src +4 dirs

364 symbols | 7 files | 43% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/layouts.rs`
- `android/gpu/forward/server/src/shadow.rs`
- `android/gpu/forward/vulkan/src/manual.rs`
- `crates/droidlayer-runtime/src/control.rs`
- `crates/droidlayer-sandbox/src/fuse.rs`
- `crates/droidlayer-sandbox/src/session.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | attachment, samples, drmFormatModifier, dstAccessMask, layerCount, ... |
| `android/gpu/forward/server/src/layouts.rs` | Default |
| `android/gpu/forward/server/src/shadow.rs` | commands, family, Copy, pool |
| `android/gpu/forward/vulkan/src/manual.rs` | _properties, count, _physicalDevice, vkEnumerateDeviceLayerProperties |
| `crates/droidlayer-runtime/src/control.rs` | code, ExitReport, signal |
| `crates/droidlayer-sandbox/src/fuse.rs` | attr, unused4, attr, offset, fh, ... |
| `crates/droidlayer-sandbox/src/session.rs` | SockFprog, effective, inheritable, permitted, apply_seccomp_app, ... |

## How to Explore

```
analyze(operation:"communities", id:"community-234")
explore(operation:"context", task:"understand server/src +4 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
