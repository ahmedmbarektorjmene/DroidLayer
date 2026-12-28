---
name: gortex-vulkan-src-3-dirs
description: "Work in the vulkan/src +3 dirs area — 1505 symbols across 13 files (74% cohesion)"
---

# vulkan/src +3 dirs

1505 symbols | 13 files | 74% cohesion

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
- `crates/droidlinux-sandbox/src/session.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | pfnInternalFree, VkImageTiling, VkDescriptorUpdateTemplate, optimalTilingFeatures, VkPrivateDataSlot, ... |
| `android/gpu/forward/protocol/src/layout.rs` | tail, client_waiters, target, host_sleeping, size, ... |
| `android/gpu/forward/protocol/src/sys.rs` | futex_wait_for, expected, ns, word, expected, ... |
| `android/gpu/forward/server/src/generated.rs` | _device, missing_vkResetCommandPool, missing_vkImportSemaphoreFdKHR, _flags, _pipelineCache, ... |
| `android/gpu/forward/server/src/rt.rs` | tail, run, control, idle |
| `android/gpu/forward/vulkan/src/android.rs` | _device, proc_addr, _imageUsage, _image, device, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | pMemoryRequirements, device, W, pScissors, queue, ... |
| `android/gpu/forward/vulkan/src/hardware_buffer.rs` | memory, memory, features, AHardwareBuffer_release, format, ... |
| `android/gpu/forward/vulkan/src/lib.rs` | version, vk_icdNegotiateLoaderICDInterfaceVersion |
| `android/gpu/forward/vulkan/src/manual.rs` | descriptorSet, pDescriptorUpdateTemplate, vkDestroyInstance, pAllocator, vkCreateDevice, ... |
| `android/gpu/forward/vulkan/src/rt.rs` | sType, chunks, _at, object, handle, ... |
| `android/gpu/forward/vulkan/src/wsi.rs` | pCount, device, pImages, vkCreateSwapchainKHR, _surface, ... |
| `crates/droidlinux-sandbox/src/session.rs` | _assert_io |

## Entry Points

- `android/gpu/forward/vulkan/src/manual.rs::vkCreateInstance`
- `android/gpu/forward/vulkan/src/manual.rs::vkUpdateDescriptorSetWithTemplate`

## Connected Communities

- **gpu/forward · put** (496 cross-edges)
- **server/src +2 dirs** (65 cross-edges)
- **droidlinux-runtime/src +4 dirs** (16 cross-edges)
- **gpu/forward · copy** (10 cross-edges)
- **gpu/forward · missing** (8 cross-edges)
- **protocol/src · ioctl** (5 cross-edges)
- **vulkan/src · CbMetadataHeader** (3 cross-edges)
- **droidlinux-runtime/src +3 dirs · close** (3 cross-edges)
- **gpu/forward · VkRenderingInfo** (2 cross-edges)
- **vulkan/src · Connection** (2 cross-edges)
- **gpu/forward · CommandBuffer** (2 cross-edges)
- **gpu/forward · VkCopyBufferInfo2** (2 cross-edges)
- **gpu/forward · body_vkCmdNextSubpass2** (2 cross-edges)
- **gpu/forward · import** (2 cross-edges)
- **gpu/forward · load_instance** (2 cross-edges)
- **gpu/forward · VkCopyBufferToImageInfo2** (2 cross-edges)
- **gpu/forward · VkCopyImageToBufferInfo2** (2 cross-edges)
- **gpu/forward · VkMappedMemoryRange** (2 cross-edges)
- **gpu/forward · VkDepthBiasInfoEXT** (2 cross-edges)
- **gpu/forward · VkCommandBufferBeginInfo** (2 cross-edges)
- **vulkan/src · Deferred** (1 cross-edges)
- **protocol/src +3 dirs · recv** (1 cross-edges)
- **gpu/forward · answer** (1 cross-edges)
- **gpu/forward · VkSamplerYcbcrConversionCreateI…** (1 cross-edges)
- **gpu/forward · VkGraphicsPipelineCreateInfo** (1 cross-edges)
- **vulkan/src · __android_log_write** (1 cross-edges)
- **gpu/forward · VkCopyDescriptorSet** (1 cross-edges)
- **gpu/forward · VkImportSemaphoreFdInfoKHR** (1 cross-edges)
- **gpu/forward · VkWriteDescriptorSet** (1 cross-edges)
- **gpu/forward · VkSubmitInfo2** (1 cross-edges)
- **vulkan/src · external_format** (1 cross-edges)
- **gpu/forward · VkSemaphoreCreateInfo** (1 cross-edges)
- **gpu/forward · VkComputePipelineCreateInfo** (1 cross-edges)
- **gpu/forward · VkSemaphoreSignalInfo** (1 cross-edges)
- **gpu/forward · VkFenceCreateInfo** (1 cross-edges)
- **gpu/forward · VkDeviceMemoryOpaqueCaptureAddr…** (1 cross-edges)
- **gpu/forward · VkBufferDeviceAddressInfo** (1 cross-edges)
- **vulkan/src · FormatQuery** (1 cross-edges)
- **gpu/forward · vkEnumerateInstanceExtensionPro…** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-707")
explore(operation:"context", task:"understand vulkan/src +3 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"android/gpu/forward/vulkan/src/manual.rs::vkCreateInstance"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
