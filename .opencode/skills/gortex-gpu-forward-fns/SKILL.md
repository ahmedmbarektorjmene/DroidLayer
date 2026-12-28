---
name: gortex-gpu-forward-fns
description: "Work in the gpu/forward · Fns area — 312 symbols across 4 files (89% cohesion)"
---

# gpu/forward · Fns

312 symbols | 4 files | 89% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/server/src/shadow.rs`
- `android/gpu/forward/vulkan/src/generated.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | srcSubresource, dstAccessMask, pNext, y, baseArrayLayer, ... |
| `android/gpu/forward/server/src/generated.rs` | vkCmdUpdateBuffer, vkSignalSemaphore, vkCmdCopyBufferToImage2, vkBindImageMemory, vkGetPhysicalDeviceExternalBufferProperties, ... |
| `android/gpu/forward/server/src/shadow.rs` | dst, copy, fns, range, dependency, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | src, fix_VkImageMemoryBarrier2, src, n, enc_n_VkImageMemoryBarrier2, ... |

## Connected Communities

- **gpu/forward · copy** (3 cross-edges)
- **server/src +2 dirs** (3 cross-edges)
- **gpu/forward · put** (2 cross-edges)
- **gpu/forward · VkImageCreateInfo** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-235")
explore(operation:"context", task:"understand gpu/forward · Fns", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
