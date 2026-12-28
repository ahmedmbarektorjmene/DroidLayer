---
name: gortex-gpu-forward-vkimagecreateinfo
description: "Work in the gpu/forward · VkImageCreateInfo area — 85 symbols across 5 files (73% cohesion)"
---

# gpu/forward · VkImageCreateInfo

85 symbols | 5 files | 73% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/layouts.rs`
- `android/gpu/forward/server/src/manual.rs`
- `android/gpu/forward/server/src/shadow.rs`
- `android/gpu/forward/vulkan/src/generated.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | pNext, mipLevels, usage, sharingMode, VkStructureType, ... |
| `android/gpu/forward/server/src/layouts.rs` | kind |
| `android/gpu/forward/server/src/manual.rs` | create_image, device, h_vkCreateImage, kind, unlink, ... |
| `android/gpu/forward/server/src/shadow.rs` | wanted_yuv, device, info, Plane, format_properties, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | enc_n_VkImageCreateInfo, n, w, W, src |

## Connected Communities

- **server/src +2 dirs** (11 cross-edges)
- **gpu/forward · load_instance** (4 cross-edges)
- **gpu/forward · copy** (2 cross-edges)
- **gpu/forward · put** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-234")
explore(operation:"context", task:"understand gpu/forward · VkImageCreateInfo", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
