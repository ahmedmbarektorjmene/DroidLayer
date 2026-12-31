---
name: gortex-vulkan-src-3-dirs
description: "Work in the vulkan/src +3 dirs area — 1557 symbols across 13 files (74% cohesion)"
---

# vulkan/src +3 dirs

1557 symbols | 13 files | 74% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/protocol/src/layout.rs`
- `android/gpu/forward/protocol/src/sys.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/server/src/rt.rs`
- `android/gpu/forward/vulkan/src/android.rs`
- `android/gpu/forward/vulkan/src/generated.rs`
- `android/gpu/forward/vulkan/src/hardware_buffer.rs`
- `android/gpu/forward/vulkan/src/lib.rs`
- `android/gpu/forward/vulkan/src/manual.rs`
- `android/gpu/forward/vulkan/src/rt.rs`
- `android/gpu/forward/vulkan/src/wsi.rs`
- `crates/droidlayer-sandbox/src/session.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | VkPipelineCache, VkImageType, VkFilter, VkDescriptorSet, VkImageUsageFlags, ... |
| `android/gpu/forward/protocol/src/layout.rs` | target, client_waiters, head, position, header, ... |
| `android/gpu/forward/protocol/src/sys.rs` | socket, futex_wait, futex_wait_for, monotonic_ns, word, ... |
| `android/gpu/forward/server/src/generated.rs` | missing_vkResetCommandPool, _pSrcCaches, _pipelineCache, _flags, missing_vkResetDescriptorPool, ... |
| `android/gpu/forward/server/src/rt.rs` | run, tail, control, idle |
| `android/gpu/forward/vulkan/src/android.rs` | _format, semaphore, fence, name, vkAcquireImageANDROID, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | waitSemaphoreCount, outs, vkCreateGraphicsPipelines, vkCmdResolveImage, commandBuffer, ... |
| `android/gpu/forward/vulkan/src/hardware_buffer.rs` | AHardwareBuffer_getNativeHandle, forget, pProperties, device, buffer, ... |
| `android/gpu/forward/vulkan/src/lib.rs` | vk_icdNegotiateLoaderICDInterfaceVersion, version |
| `android/gpu/forward/vulkan/src/manual.rs` | _device, vkGetFenceStatus, _pCreateInfo, version, privateDataSlot, ... |
| `android/gpu/forward/vulkan/src/rt.rs` | value, op, send_fd, put, put, ... |
| `android/gpu/forward/vulkan/src/wsi.rs` | queue, pCreateInfo, device, Swapchain, semaphore, ... |
| `crates/droidlayer-sandbox/src/session.rs` | _assert_io |

## Entry Points

- `android/gpu/forward/vulkan/src/manual.rs::vkCreateInstance`

## Connected Communities

- **gpu/forward · put** (490 cross-edges)
- **server/src +2 dirs** (64 cross-edges)
- **droidlayer-runtime/src +5 dirs** (16 cross-edges)
- **gpu/forward · copy** (7 cross-edges)
- **gpu/forward · missing** (7 cross-edges)
- **protocol/src · ioctl** (4 cross-edges)
- **vulkan/src · Connection** (3 cross-edges)
- **droidlayer-sandbox/src +2 dirs · close** (3 cross-edges)
- **vulkan/src · CbMetadataHeader** (3 cross-edges)
- **gpu/forward · VkSamplerYcbcrConversionCreateI…** (2 cross-edges)
- **gpu/forward · VkMappedMemoryRange** (2 cross-edges)
- **gpu/forward · VkCommandBufferBeginInfo** (2 cross-edges)
- **gpu/forward · load_instance** (2 cross-edges)
- **gpu/forward · VkCopyBufferInfo2** (2 cross-edges)
- **gpu/forward · import** (2 cross-edges)
- **gpu/forward · VkRenderingInfo** (2 cross-edges)
- **gpu/forward · VkDepthBiasInfoEXT** (2 cross-edges)
- **gpu/forward · VkSubpassEndInfo** (2 cross-edges)
- **gpu/forward · VkCopyImageInfo2** (2 cross-edges)
- **vulkan/src · FormatQuery** (1 cross-edges)
- **gpu/forward · VkDeviceMemoryOpaqueCaptureAddr…** (1 cross-edges)
- **gpu/forward · VkSubmitInfo2** (1 cross-edges)
- **gpu/forward · VkImageViewCreateInfo** (1 cross-edges)
- **gpu/forward · VkBufferDeviceAddressInfo** (1 cross-edges)
- **vulkan/src · external_format** (1 cross-edges)
- **gpu/forward · answer** (1 cross-edges)
- **gpu/forward · VkComputePipelineCreateInfo** (1 cross-edges)
- **vulkan/src · Deferred** (1 cross-edges)
- **gpu/forward · VkImportSemaphoreFdInfoKHR** (1 cross-edges)
- **vulkan/src · __android_log_write** (1 cross-edges)
- **protocol/src +3 dirs** (1 cross-edges)
- **gpu/forward · VkGraphicsPipelineCreateInfo** (1 cross-edges)
- **gpu/forward · vkEnumerateInstanceExtensionPro…** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-700")
explore(operation:"context", task:"understand vulkan/src +3 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"android/gpu/forward/vulkan/src/manual.rs::vkCreateInstance"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
