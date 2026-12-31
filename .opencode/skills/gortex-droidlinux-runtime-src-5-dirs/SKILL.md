---
name: gortex-droidlinux-runtime-src-5-dirs
description: "Work in the droidlinux-runtime/src +5 dirs area — 176 symbols across 9 files (78% cohesion)"
---

# droidlinux-runtime/src +5 dirs

176 symbols | 9 files | 78% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/sys.rs`
- `android/gpu/forward/vulkan/src/hardware_buffer.rs`
- `crates/droidlinux-runtime/src/config.rs`
- `crates/droidlinux-runtime/src/layout.rs`
- `crates/droidlinux-runtime/src/network.rs`
- `crates/droidlinux-sandbox/src/bin/droidlinux-sandbox.rs`
- `crates/droidlinux-sandbox/src/property.rs`
- `crates/droidlinuxd/src/main.rs`
- `crates/droidlinuxd/src/presenter.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/sys.rs` | count_handles, handles, timeout_nsec, size, wait, ... |
| `android/gpu/forward/vulkan/src/hardware_buffer.rs` | hal_format, vk_format, format, fourcc |
| `crates/droidlinux-runtime/src/config.rs` | resolved_render_node |
| `crates/droidlinux-runtime/src/layout.rs` | session_log |
| `crates/droidlinux-runtime/src/network.rs` | dir, clear_published |
| `crates/droidlinux-sandbox/src/bin/droidlinux-sandbox.rs` | usage, main |
| `crates/droidlinux-sandbox/src/property.rs` | name, find |
| `crates/droidlinuxd/src/main.rs` | spec, package, ensure_android_session, gpu_daemon, listener, ... |
| `crates/droidlinuxd/src/presenter.rs` | fd, msg, is_eventfd, try_receive, fence, ... |

## Entry Points

- `crates/droidlinux-sandbox/src/bin/droidlinux-sandbox.rs::main`

## Connected Communities

- **droidlinux-sandbox/src · setup_mounts** (5 cross-edges)
- **droidlinux-runtime/src +2 dirs · main** (4 cross-edges)
- **droidlinux-runtime/src +1 dirs · ControlResponse** (3 cross-edges)
- **gpu/forward · put** (2 cross-edges)
- **droidlinux-sandbox/src +2 dirs · close** (2 cross-edges)
- **droidlinuxd/src · check_executable** (2 cross-edges)
- **droidlinux-sandbox/src · PropArea** (1 cross-edges)
- **droidlinuxd/src · run** (1 cross-edges)
- **droidlinux-runtime/src · HostNetworkPublisher** (1 cross-edges)
- **droidlinux-runtime/src · sync_installed_app_at** (1 cross-edges)
- **droidlinux-runtime/src +1 dirs · handle_client** (1 cross-edges)
- **protocol/src · ioctl** (1 cross-edges)
- **server/src +2 dirs** (1 cross-edges)
- **droidlinuxd/src · DisplayFrameMessage** (1 cross-edges)
- **protocol/src +3 dirs** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-760")
explore(operation:"context", task:"understand droidlinux-runtime/src +5 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlinux-sandbox/src/bin/droidlinux-sandbox.rs::main"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
