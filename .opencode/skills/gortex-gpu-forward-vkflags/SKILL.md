---
name: gortex-gpu-forward-vkflags
description: "Work in the gpu/forward · VkFlags area — 84 symbols across 2 files (91% cohesion)"
---

# gpu/forward · VkFlags

84 symbols | 2 files | 91% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/vulkan/src/generated.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | VkSemaphoreCreateFlags, VkFlags, VkPipelineCompilerControlFlagsAMD, VkDeviceQueueCreateFlags, VkAttachmentDescriptionFlags, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | dependencyFlags |

## How to Explore

```
analyze(operation:"communities", id:"community-700")
explore(operation:"context", task:"understand gpu/forward · VkFlags", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
