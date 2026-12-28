---
name: gortex-gpu-forward-put
description: "Work in the gpu/forward · put area — 1892 symbols across 4 files (69% cohesion)"
---

# gpu/forward · put

1892 symbols | 4 files | 69% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/vulkan/src/generated.rs`
- `android/gpu/forward/vulkan/src/rt.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | VkShaderStageFlags, arrayPitch, VkStencilFaceFlags, VkDynamicState, extent, ... |
| `android/gpu/forward/server/src/generated.rs` | _commandBuffer, _device, _pRegions, _pAllocator, _dstBuffer, ... |
| `android/gpu/forward/vulkan/src/generated.rs` | outs, commandBuffer, w, src, W, ... |
| `android/gpu/forward/vulkan/src/rt.rs` | W, size, W, w, offset_of, ... |

## Connected Communities

- **vulkan/src +3 dirs** (155 cross-edges)
- **gpu/forward · copy** (120 cross-edges)
- **gpu/forward · VkAttachmentReference2** (4 cross-edges)
- **gpu/forward · VkSemaphoreSubmitInfo** (3 cross-edges)
- **gpu/forward · VkDescriptorSetLayoutCreateInfo** (2 cross-edges)
- **gpu/forward · image_to_image** (2 cross-edges)
- **gpu/forward · missing** (2 cross-edges)
- **gpu/forward · VkEventCreateInfo** (1 cross-edges)
- **gpu/forward · VkMutableDescriptorTypeListEXT** (1 cross-edges)
- **gpu/forward · VkMemoryBarrier2** (1 cross-edges)
- **gpu/forward · VkSpecializationInfo** (1 cross-edges)
- **gpu/forward · VkMemoryGetFdInfoKHR** (1 cross-edges)
- **gpu/forward · VkBufferMemoryRequirementsInfo2** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceSparseImageForm…** (1 cross-edges)
- **gpu/forward · VkBufferDeviceAddressInfo** (1 cross-edges)
- **gpu/forward · VkPipelineInputAssemblyStateCre…** (1 cross-edges)
- **gpu/forward · VkCommandBufferAllocateInfo** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceExternalSemapho…** (1 cross-edges)
- **gpu/forward · VkSubpassDependency2** (1 cross-edges)
- **gpu/forward · VkSubpassDescription2** (1 cross-edges)
- **gpu/forward · VkVertexInputBindingDescription…** (1 cross-edges)
- **gpu/forward · VkSemaphoreGetFdInfoKHR** (1 cross-edges)
- **gpu/forward · VkPipelineRasterizationStateCre…** (1 cross-edges)
- **gpu/forward · VkPipelineShaderStageCreateInfo** (1 cross-edges)
- **gpu/forward · VkImageResolve2** (1 cross-edges)
- **gpu/forward · VkBufferMemoryBarrier2** (1 cross-edges)
- **gpu/forward · VkImageBlit2** (1 cross-edges)
- **gpu/forward · VkSamplerYcbcrConversionCreateI…** (1 cross-edges)
- **gpu/forward · VkDependencyInfo** (1 cross-edges)
- **gpu/forward · VkCommandBufferSubmitInfo** (1 cross-edges)
- **gpu/forward · VkImageCopy2** (1 cross-edges)
- **gpu/forward · VkFenceGetFdInfoKHR** (1 cross-edges)
- **gpu/forward · Fns** (1 cross-edges)
- **gpu/forward · VkFramebufferAttachmentImageInfo** (1 cross-edges)
- **gpu/forward · VkRenderPassStripeInfoARM** (1 cross-edges)
- **gpu/forward · VkPipelineDepthStencilStateCrea…** (1 cross-edges)
- **gpu/forward · VkPipelineTessellationStateCrea…** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceImageFormatInfo2** (1 cross-edges)
- **gpu/forward · VkSubpassDescription** (1 cross-edges)
- **gpu/forward · VkDeviceBufferMemoryRequirements** (1 cross-edges)
- **gpu/forward · VkDeviceQueueCreateInfo** (1 cross-edges)
- **gpu/forward · VkVertexInputAttributeDescripti…** (1 cross-edges)
- **gpu/forward · VkPresentRegionKHR** (1 cross-edges)
- **gpu/forward · VkAttachmentDescription2** (1 cross-edges)
- **gpu/forward · VkImageMemoryRequirementsInfo2** (1 cross-edges)
- **gpu/forward · VkBindBufferMemoryInfo** (1 cross-edges)
- **gpu/forward · VkPhysicalDeviceExternalBufferI…** (1 cross-edges)
- **gpu/forward · VkSamplerCreateInfo** (1 cross-edges)
- **gpu/forward · VkBufferViewCreateInfo** (1 cross-edges)
- **gpu/forward · VkBindImageMemoryInfo** (1 cross-edges)
- **gpu/forward · VkQueryPoolCreateInfo** (1 cross-edges)
- **gpu/forward · VkMemoryAllocateInfo** (1 cross-edges)
- **gpu/forward · VkImageSparseMemoryRequirements…** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-709")
explore(operation:"context", task:"understand gpu/forward · put", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
