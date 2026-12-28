---
name: gortex-gpu-forward-missing
description: "Work in the gpu/forward · missing area — 1037 symbols across 7 files (80% cohesion)"
---

# gpu/forward · missing

1037 symbols | 7 files | 80% cohesion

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
| `android/gpu/forward/protocol/src/generated.rs` | VkCommandBuffer, VkShaderModule, VkPipelineStageFlags2, PFN_vkVoidFunction, VkAccessFlags3KHR, ... |
| `android/gpu/forward/server/src/generated.rs` | _pDynamicOffsets, _commandBuffer, missing_vkCmdSetLineStipple, _pMemoryRequirements, _query, ... |
| `android/gpu/forward/server/src/rt.rs` | command, missing |
| `android/gpu/forward/vulkan/src/generated.rs` | commandBuffer, commandBuffer, ids, commandBuffer, event, ... |
| `android/gpu/forward/vulkan/src/lib.rs` | name, _instance, name, instance, vk_icdGetPhysicalDeviceProcAddr, ... |
| `android/gpu/forward/vulkan/src/manual.rs` | name, name, _instance, physical_proc_addr, vkGetInstanceProcAddr |
| `android/gpu/forward/vulkan/src/wsi.rs` | vkGetPhysicalDeviceSurfaceSupportKHR, _surface, _physical, _family, pSupported |

## Connected Communities

- **gpu/forward · put** (15 cross-edges)
- **vulkan/src +3 dirs** (5 cross-edges)
- **gpu/forward · load_instance** (2 cross-edges)
- **droidlinux-runtime/src +4 dirs** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-232")
explore(operation:"context", task:"understand gpu/forward · missing", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
