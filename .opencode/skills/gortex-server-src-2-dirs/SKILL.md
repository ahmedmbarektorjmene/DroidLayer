---
name: gortex-server-src-2-dirs
description: "Work in the server/src +2 dirs area — 1061 symbols across 8 files (80% cohesion)"
---

# server/src +2 dirs

1061 symbols | 8 files | 80% cohesion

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
| `android/gpu/forward/server/src/compressed.rs` | flags, record, s, s, s, ... |
| `android/gpu/forward/server/src/generated.rs` | rec, s, h_vkSetEvent, s, rec, ... |
| `android/gpu/forward/server/src/manual.rs` | s, hide_unshareable, record, s, fd, ... |
| `android/gpu/forward/server/src/rt.rs` | family, at, record, sType, next, ... |
| `android/gpu/forward/server/src/shadow.rs` | destroy_foreign, dst, s, hands_over, record, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | vkGetPhysicalDeviceMemoryProperties2, device, pSupport, pExternalBufferProperties, physicalDevice, ... |
| `android/gpu/forward/vulkan/src/manual.rs` | pSubmits, vkQueueSubmit, fence, submitCount, queue |
| `crates/droidlinux-sandbox/src/property.rs` | serial_area, value, name, add |

## Entry Points

- `android/gpu/forward/vulkan/src/manual.rs::vkQueueSubmit`
- `android/gpu/forward/server/src/manual.rs::h_vkCreateDevice`
- `android/gpu/forward/server/src/manual.rs::h_vkEnumerateDeviceExtensionProperties`
- `android/gpu/forward/server/src/manual.rs::h_vkAllocateMemory`

## Connected Communities

- **server/src · patch_chain** (111 cross-edges)
- **vulkan/src +3 dirs** (62 cross-edges)
- **gpu/forward · load_instance** (22 cross-edges)
- **gpu/forward · put** (12 cross-edges)
- **gpu/forward · VkImageCreateInfo** (11 cross-edges)
- **gpu/forward · image_to_image** (6 cross-edges)
- **protocol/src · ioctl** (4 cross-edges)
- **droidlinux-runtime/src +4 dirs** (4 cross-edges)
- **gpu/forward · Fns** (4 cross-edges)
- **droidlinux-sandbox/src · PropArea** (2 cross-edges)
- **server/src +1 dirs** (2 cross-edges)
- **droidlinux-runtime/src +3 dirs · close** (2 cross-edges)
- **server/src · luts** (1 cross-edges)
- **server/src · select_partition** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-230")
explore(operation:"context", task:"understand server/src +2 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"android/gpu/forward/vulkan/src/manual.rs::vkQueueSubmit"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
