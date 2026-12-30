---
name: gortex-gpu-forward-put
description: "Work in the gpu/forward · put area — 2033 symbols across 5 files (67% cohesion)"
---

# gpu/forward · put

2033 symbols | 5 files | 67% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/vulkan/src/generated.rs`
- `android/gpu/forward/vulkan/src/manual.rs`
- `android/gpu/forward/vulkan/src/rt.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | VkDynamicState, x, optimalTilingFeatures, width, size, ... |
| `android/gpu/forward/server/src/generated.rs` | _sampler, missing_vkDestroySampler, _device, _pAllocator |
| `android/gpu/forward/vulkan/src/generated.rs` | ids, body_vkCmdSetDepthBiasEnable, pSampler, commandBuffer, W, ... |
| `android/gpu/forward/vulkan/src/manual.rs` | device, pQueueInfo, queueIndex, device, pQueue, ... |
| `android/gpu/forward/vulkan/src/rt.rs` | W, enc_pod, W, pointer, new_dispatchable, ... |

## Connected Communities

- **gpu/forward · copy** (124 cross-edges)
- **vulkan/src +3 dirs** (116 cross-edges)
- **gpu/forward · VkAttachmentReference2** (5 cross-edges)
- **gpu/forward · VkSemaphoreSubmitInfo** (3 cross-edges)
- **gpu/forward · VkRenderingAttachmentInfo** (3 cross-edges)
- **gpu/forward · image_to_image** (2 cross-edges)
- **gpu/forward · VkBufferMemoryBarrier** (2 cross-edges)
- **gpu/forward · VkMemoryBarrier** (2 cross-edges)
- **gpu/forward · VkBufferImageCopy2** (2 cross-edges)
- **gpu/forward · VkSubpassBeginInfo** (2 cross-edges)
- **gpu/forward · VkFenceGetFdInfoKHR** (1 cross-edges)
- **gpu/forward · VkSpecializationInfo** (1 cross-edges)
- **gpu/forward · VkBufferDeviceAddressInfo** (1 cross-edges)
- **gpu/forward · VkPipelineDepthStencilStateCrea…** (1 cross-edges)
- **gpu/forward · VkCommandBufferSubmitInfo** (1 cross-edges)
- **gpu/forward · VkImageResolve2** (1 cross-edges)
- **gpu/forward · VkSemaphoreGetFdInfoKHR** (1 cross-edges)
- **gpu/forward · VkEventCreateInfo** (1 cross-edges)
- **gpu/forward · VkDependencyInfo** (1 cross-edges)
- **protocol/src · ioctl** (1 cross-edges)
- **gpu/forward · VkBindImageMemoryInfo** (1 cross-edges)
- **gpu/forward · VkPipelineTessellationStateCrea…** (1 cross-edges)
- **gpu/forward · VkImageMemoryRequirementsInfo2** (1 cross-edges)
- **gpu/forward · VkMemoryGetFdInfoKHR** (1 cross-edges)
- **gpu/forward · VkBufferMemoryRequirementsInfo2** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceSparseImageForm…** (1 cross-edges)
- **gpu/forward · VkRenderPassStripeInfoARM** (1 cross-edges)
- **gpu/forward · VkMutableDescriptorTypeListEXT** (1 cross-edges)
- **gpu/forward · VkCopyDescriptorSet** (1 cross-edges)
- **gpu/forward · VkPresentRegionKHR** (1 cross-edges)
- **gpu/forward · VkMemoryBarrier2** (1 cross-edges)
- **gpu/forward · VkPipelineShaderStageCreateInfo** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceExternalSemapho…** (1 cross-edges)
- **gpu/forward · VkBufferMemoryBarrier2** (1 cross-edges)
- **gpu/forward · VkImageBlit2** (1 cross-edges)
- **gpu/forward · missing** (1 cross-edges)
- **gpu/forward · VkSubpassDescription2** (1 cross-edges)
- **gpu/forward · VkWriteDescriptorSet** (1 cross-edges)
- **gpu/forward · VkBindBufferMemoryInfo** (1 cross-edges)
- **gpu/forward · VkQueryPoolCreateInfo** (1 cross-edges)
- **gpu/forward · VkImageSparseMemoryRequirements…** (1 cross-edges)
- **gpu/forward · VkFramebufferAttachmentImageInfo** (1 cross-edges)
- **gpu/forward · VkCommandBufferInheritanceInfo** (1 cross-edges)
- **gpu/forward · VkDescriptorSetLayoutBinding** (1 cross-edges)
- **gpu/forward · VkMemoryAllocateInfo** (1 cross-edges)
- **gpu/forward · VkDeviceQueueCreateInfo** (1 cross-edges)
- **gpu/forward · VkVertexInputAttributeDescripti…** (1 cross-edges)
- **gpu/forward · VkSubpassDescription** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceExternalBufferI…** (1 cross-edges)
- **gpu/forward · VkVertexInputBindingDescription…** (1 cross-edges)
- **gpu/forward · VkSemaphoreSignalInfo** (1 cross-edges)
- **gpu/forward · VkImageCopy2** (1 cross-edges)
- **gpu/forward · VkSamplerCreateInfo** (1 cross-edges)
- **gpu/forward · VkAttachmentDescription2** (1 cross-edges)
- **gpu/forward · VkBufferViewCreateInfo** (1 cross-edges)
- **server/src +2 dirs** (1 cross-edges)
- **gpu/forward · VkPipelineRasterizationStateCre…** (1 cross-edges)
- **gpu/forward · VkSemaphoreCreateInfo** (1 cross-edges)
- **gpu/forward · VkSubpassEndInfo** (1 cross-edges)
- **gpu/forward · Fns** (1 cross-edges)
- **gpu/forward · VkFenceCreateInfo** (1 cross-edges)
- **gpu/forward · VkBufferCopy2** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceImageFormatInfo2** (1 cross-edges)
- **gpu/forward · VkPipelineInputAssemblyStateCre…** (1 cross-edges)
- **gpu/forward · VkCommandPoolCreateInfo** (1 cross-edges)
- **gpu/forward · VkSubpassDependency2** (1 cross-edges)
- **gpu/forward · VkCommandBufferAllocateInfo** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-702")
explore(operation:"context", task:"understand gpu/forward · put", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
