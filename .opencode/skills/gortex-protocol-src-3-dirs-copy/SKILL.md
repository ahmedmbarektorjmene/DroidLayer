---
name: gortex-protocol-src-3-dirs-copy
description: "Work in the protocol/src +3 dirs · Copy area — 275 symbols across 6 files (36% cohesion)"
---

# protocol/src +3 dirs · Copy

275 symbols | 6 files | 36% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/protocol/src/layout.rs`
- `android/gpu/forward/server/src/shadow.rs`
- `android/gpu/forward/vulkan/src/manual.rs`
- `crates/droidlayer-sandbox/src/lib.rs`
- `crates/droidlayer-sandbox/src/session.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | descriptorCount, residencyNonResidentStrict, VkViewport, x, shaderRoundingModeRTZFloat16, ... |
| `android/gpu/forward/protocol/src/layout.rs` | op, Header, size |
| `android/gpu/forward/server/src/shadow.rs` | pool, commands, family, Copy |
| `android/gpu/forward/vulkan/src/manual.rs` | _physicalDevice, count, _properties, vkEnumerateDeviceLayerProperties |
| `crates/droidlayer-sandbox/src/lib.rs` | pid, id, running, TaskRuntimeStatus |
| `crates/droidlayer-sandbox/src/session.rs` | apply_seccomp_app, effective, filter, code, jf, ... |

## How to Explore

```
analyze(operation:"communities", id:"community-233")
explore(operation:"context", task:"understand protocol/src +3 dirs · Copy", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
