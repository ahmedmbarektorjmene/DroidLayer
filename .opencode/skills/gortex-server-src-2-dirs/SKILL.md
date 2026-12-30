---
name: gortex-server-src-2-dirs
description: "Work in the server/src +2 dirs area — 1069 symbols across 8 files (80% cohesion)"
---

# server/src +2 dirs

1069 symbols | 8 files | 80% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/server/src/compressed.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/server/src/manual.rs`
- `android/gpu/forward/server/src/rt.rs`
- `android/gpu/forward/server/src/shadow.rs`
- `android/gpu/forward/vulkan/src/generated.rs`
- `android/gpu/forward/vulkan/src/manual.rs`
- `crates/droidlinux-sandbox/src/property.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/server/src/compressed.rs` | storage, tiling, strip_features, s, image, ... |
| `android/gpu/forward/server/src/generated.rs` | h_vkDestroyInstance, rec, h_vkCmdEndRenderPass, s, s, ... |
| `android/gpu/forward/server/src/manual.rs` | pad, host_has_extension, fd, s, _record, ... |
| `android/gpu/forward/server/src/rt.rs` | queue_family, id, h, send_fd, handle, ... |
| `android/gpu/forward/server/src/shadow.rs` | h_vkCmdPipelineBarrier, h_vkBindImageMemory2, s, record, s, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | physicalDevice, pFeatures, pCreateInfo, vkGetImageDrmFormatModifierPropertiesEXT, vkGetPhysicalDeviceFeatures2, ... |
| `android/gpu/forward/vulkan/src/manual.rs` | submitCount, vkQueueSubmit, queue, fence, pSubmits |
| `crates/droidlinux-sandbox/src/property.rs` | name, serial_area, value, add |

## Entry Points

- `android/gpu/forward/vulkan/src/manual.rs::vkQueueSubmit`
- `android/gpu/forward/server/src/manual.rs::h_vkCreateDevice`
- `android/gpu/forward/server/src/manual.rs::h_vkEnumerateDeviceExtensionProperties`

## Connected Communities

- **server/src · patch_chain** (112 cross-edges)
- **vulkan/src +3 dirs** (62 cross-edges)
- **gpu/forward · load_instance** (22 cross-edges)
- **gpu/forward · put** (12 cross-edges)
- **gpu/forward · VkImageCreateInfo** (11 cross-edges)
- **gpu/forward · image_to_image** (6 cross-edges)
- **droidlinux-runtime/src +5 dirs** (4 cross-edges)
- **protocol/src · ioctl** (4 cross-edges)
- **gpu/forward · Fns** (4 cross-edges)
- **server/src +1 dirs** (2 cross-edges)
- **droidlinux-sandbox/src · PropArea** (2 cross-edges)
- **droidlinux-sandbox/src +2 dirs · close** (2 cross-edges)
- **server/src · select_partition** (1 cross-edges)
- **server/src · luts** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-231")
explore(operation:"context", task:"understand server/src +2 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"android/gpu/forward/vulkan/src/manual.rs::vkQueueSubmit"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
