---
name: gortex-gpu-forward-load-instance
description: "Work in the gpu/forward · load_instance area — 333 symbols across 10 files (85% cohesion)"
---

# gpu/forward · load_instance

333 symbols | 10 files | 85% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/generated.rs`
- `android/gpu/forward/protocol/src/layout.rs`
- `android/gpu/forward/protocol/src/sys.rs`
- `android/gpu/forward/server/src/compressed.rs`
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/server/src/gpu.rs`
- `android/gpu/forward/server/src/main.rs`
- `android/gpu/forward/server/src/probe.rs`
- `android/gpu/forward/server/src/rt.rs`
- `android/gpu/forward/vulkan/src/rt.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/generated.rs` | PFN_vkAllocateMemory, PFN_vkGetDeviceMemoryOpaqueCaptureAddress, PFN_vkCmdEndRendering, PFN_vkGetQueryPoolResults, PFN_vkCmdSetStencilOp, ... |
| `android/gpu/forward/protocol/src/layout.rs` | shm_size, render_node, Hello, android, protocol, ... |
| `android/gpu/forward/protocol/src/sys.rs` | base, result, fd, socket, size, ... |
| `android/gpu/forward/server/src/compressed.rs` | Decoder, PushDescriptorSet, kernel, luts, layout, ... |
| `android/gpu/forward/server/src/generated.rs` | gipa, gipa, load_global, handle, handle, ... |
| `android/gpu/forward/server/src/gpu.rs` | first_nvidia, pci_address, pci, driver, render_node, ... |
| `android/gpu/forward/server/src/main.rs` | socket, imported, load_vulkan, all_layouts, host_memory, ... |
| `android/gpu/forward/server/src/probe.rs` | mappable_vram, memfd, vram, imported, gpu, ... |
| `android/gpu/forward/server/src/rt.rs` | gipa, fail, unknown, imported, android, ... |
| `android/gpu/forward/vulkan/src/rt.rs` | connect, socket_path, ensure_connected |

## Entry Points

- `android/gpu/forward/server/src/generated.rs::Fns.load_instance`
- `android/gpu/forward/server/src/main.rs::main`

## Connected Communities

- **server/src +2 dirs** (4 cross-edges)
- **droidlinux-runtime/src +3 dirs · close** (4 cross-edges)
- **droidlinux-runtime/src +4 dirs** (3 cross-edges)
- **protocol/src · ioctl** (2 cross-edges)
- **protocol/src +3 dirs · recv** (2 cross-edges)
- **gpu/forward · missing** (1 cross-edges)
- **vulkan/src +3 dirs** (1 cross-edges)
- **gpu/forward · count** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-229")
explore(operation:"context", task:"understand gpu/forward · load_instance", format:"gcx")
relations(operation:"usages", target:{symbol:"android/gpu/forward/server/src/generated.rs::Fns.load_instance"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
