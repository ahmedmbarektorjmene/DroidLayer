---
name: gortex-droidlayer-runtime-src-5-dirs
description: "Work in the droidlayer-runtime/src +5 dirs area — 176 symbols across 9 files (78% cohesion)"
---

# droidlayer-runtime/src +5 dirs

176 symbols | 9 files | 78% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/sys.rs`
- `android/gpu/forward/vulkan/src/hardware_buffer.rs`
- `crates/droidlayer-runtime/src/config.rs`
- `crates/droidlayer-runtime/src/layout.rs`
- `crates/droidlayer-runtime/src/network.rs`
- `crates/droidlayer-sandbox/src/bin/droidlayer-sandbox.rs`
- `crates/droidlayer-sandbox/src/property.rs`
- `crates/droidlayerd/src/main.rs`
- `crates/droidlayerd/src/presenter.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/sys.rs` | count_handles, handles, timeout_nsec, size, wait, ... |
| `android/gpu/forward/vulkan/src/hardware_buffer.rs` | hal_format, vk_format, format, fourcc |
| `crates/droidlayer-runtime/src/config.rs` | resolved_render_node |
| `crates/droidlayer-runtime/src/layout.rs` | session_log |
| `crates/droidlayer-runtime/src/network.rs` | dir, clear_published |
| `crates/droidlayer-sandbox/src/bin/droidlayer-sandbox.rs` | usage, main |
| `crates/droidlayer-sandbox/src/property.rs` | name, find |
| `crates/droidlayerd/src/main.rs` | spec, package, ensure_android_session, gpu_daemon, listener, ... |
| `crates/droidlayerd/src/presenter.rs` | fd, msg, is_eventfd, try_receive, fence, ... |

## Entry Points

- `crates/droidlayer-sandbox/src/bin/droidlayer-sandbox.rs::main`

## Connected Communities

- **droidlayer-sandbox/src · setup_mounts** (5 cross-edges)
- **droidlayer-runtime/src +2 dirs · main** (4 cross-edges)
- **droidlayer-runtime/src +1 dirs · ControlResponse** (3 cross-edges)
- **gpu/forward · put** (2 cross-edges)
- **droidlayer-sandbox/src +2 dirs · close** (2 cross-edges)
- **droidlayerd/src · check_executable** (2 cross-edges)
- **droidlayer-sandbox/src · PropArea** (1 cross-edges)
- **droidlayerd/src · run** (1 cross-edges)
- **droidlayer-runtime/src · HostNetworkPublisher** (1 cross-edges)
- **droidlayer-runtime/src · sync_installed_app_at** (1 cross-edges)
- **droidlayer-runtime/src +1 dirs · handle_client** (1 cross-edges)
- **protocol/src · ioctl** (1 cross-edges)
- **server/src +2 dirs** (1 cross-edges)
- **droidlayerd/src · DisplayFrameMessage** (1 cross-edges)
- **protocol/src +3 dirs** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-760")
explore(operation:"context", task:"understand droidlayer-runtime/src +5 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlayer-sandbox/src/bin/droidlayer-sandbox.rs::main"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
