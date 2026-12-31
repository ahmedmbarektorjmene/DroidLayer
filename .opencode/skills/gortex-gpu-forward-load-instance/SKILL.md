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
| `android/gpu/forward/protocol/src/generated.rs` | PFN_vkCmdBindIndexBuffer, PFN_vkCmdBindPipeline, PFN_vkCreateSemaphore, PFN_vkCmdSetColorWriteEnableEXT, PFN_vkCmdSetDepthTestEnable, ... |
| `android/gpu/forward/protocol/src/layout.rs` | protocol, android, Hello, magic, magic, ... |
| `android/gpu/forward/protocol/src/sys.rs` | bytes, Shm, base, check, create, ... |
| `android/gpu/forward/server/src/compressed.rs` | gdpa, push, storage, physical, s, ... |
| `android/gpu/forward/server/src/generated.rs` | handle, load_instance, load_global, gipa, gipa, ... |
| `android/gpu/forward/server/src/gpu.rs` | pci, physical, pci, first_nvidia, pci_address, ... |
| `android/gpu/forward/server/src/main.rs` | gpu, listener, serve, socket, path, ... |
| `android/gpu/forward/server/src/probe.rs` | memfd, probe, gdpa, device, gpu, ... |
| `android/gpu/forward/server/src/rt.rs` | imported, fail, gpu, new, gipa, ... |
| `android/gpu/forward/vulkan/src/rt.rs` | ensure_connected, socket_path, connect |

## Entry Points

- `android/gpu/forward/server/src/generated.rs::Fns.load_instance`
- `android/gpu/forward/server/src/main.rs::main`

## Connected Communities

- **server/src +2 dirs** (4 cross-edges)
- **droidlayer-runtime/src +5 dirs** (3 cross-edges)
- **droidlayer-sandbox/src +2 dirs · close** (3 cross-edges)
- **protocol/src · ioctl** (2 cross-edges)
- **protocol/src +3 dirs** (2 cross-edges)
- **gpu/forward · missing** (1 cross-edges)
- **droidlayer-runtime/src +1 dirs · handle_client** (1 cross-edges)
- **gpu/forward · put** (1 cross-edges)
- **gpu/forward · count** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-230")
explore(operation:"context", task:"understand gpu/forward · load_instance", format:"gcx")
relations(operation:"usages", target:{symbol:"android/gpu/forward/server/src/generated.rs::Fns.load_instance"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
