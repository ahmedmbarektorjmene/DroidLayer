---
name: gortex-gpu-forward-missing
description: "Work in the gpu/forward · missing area — 1121 symbols across 7 files (79% cohesion)"
---

# gpu/forward · missing

1121 symbols | 7 files | 79% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/server/src/rt.rs`
- `android/gpu/forward/vulkan/src/generated.rs`
- `android/gpu/forward/vulkan/src/lib.rs`
- `android/gpu/forward/vulkan/src/manual.rs`
- `android/gpu/forward/vulkan/src/wsi.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | VkQueryControlFlags, VkCommandBuffer, VkInstance, VkPipelineStageFlags2, VkStencilOp, ... |
| `android/gpu/forward/server/src/generated.rs` | _format, _pAllocator, _pFeatures, missing_vkGetPhysicalDeviceFeatures, missing_vkResetQueryPool, ... |
| `android/gpu/forward/server/src/rt.rs` | command, missing |
| `android/gpu/forward/vulkan/src/generated.rs` | reference, commandBuffer, vkCmdResetEvent2, w, maxDrawCount, ... |
| `android/gpu/forward/vulkan/src/lib.rs` | vk_icdGetInstanceProcAddr, _instance, instance, vk_icdGetPhysicalDeviceProcAddr, name, ... |
| `android/gpu/forward/vulkan/src/manual.rs` | vkGetInstanceProcAddr, name, physical_proc_addr, name, _instance |
| `android/gpu/forward/vulkan/src/wsi.rs` | vkGetPhysicalDeviceSurfaceSupportKHR, _surface, pSupported, _physical, _family |

## Connected Communities

- **gpu/forward · put** (34 cross-edges)
- **vulkan/src +3 dirs** (22 cross-edges)
- **gpu/forward · load_instance** (2 cross-edges)
- **droidlinux-runtime/src +5 dirs** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-233")
explore(operation:"context", task:"understand gpu/forward · missing", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
