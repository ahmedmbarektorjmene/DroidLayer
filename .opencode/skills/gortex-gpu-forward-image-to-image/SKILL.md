---
name: gortex-gpu-forward-image-to-image
description: "Work in the gpu/forward · image_to_image area — 108 symbols across 3 files (76% cohesion)"
---

# gpu/forward · image_to_image

108 symbols | 3 files | 76% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/compressed.rs`
- `android/gpu/forward/vulkan/src/generated.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | dstAccessMask, dstQueueFamilyIndex, size, srcQueueFamilyIndex, bufferRowLength, ... |
| `android/gpu/forward/server/src/compressed.rs` | subresources, buffer_to_image, dst_stage, linear, height, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | w, W, fix_VkImageMemoryBarrier, W, w, ... |

## Connected Communities

- **server/src +2 dirs** (5 cross-edges)
- **gpu/forward · copy** (5 cross-edges)
- **gpu/forward · put** (2 cross-edges)
- **server/src · pipeline** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-221")
explore(operation:"context", task:"understand gpu/forward · image_to_image", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
