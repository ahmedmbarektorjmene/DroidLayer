---
name: gortex-droidlinux-runtime-src-4-dirs
description: "Work in the droidlinux-runtime/src +4 dirs area — 130 symbols across 7 files (73% cohesion)"
---

# droidlinux-runtime/src +4 dirs

130 symbols | 7 files | 73% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/sys.rs`
- `android/gpu/forward/vulkan/src/hardware_buffer.rs`
- `crates/droidlinux-runtime/src/config.rs`
- `crates/droidlinux-runtime/src/network.rs`
- `crates/droidlinux-sandbox/src/property.rs`
- `crates/droidlinuxd/src/main.rs`
- `crates/droidlinuxd/src/presenter.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/sys.rs` | wait, points, handles, pad, deadline_ns, ... |
| `android/gpu/forward/vulkan/src/hardware_buffer.rs` | hal_format, fourcc, format, vk_format |
| `crates/droidlinux-runtime/src/config.rs` | resolved_render_node |
| `crates/droidlinux-runtime/src/network.rs` | clear_published, dir |
| `crates/droidlinux-sandbox/src/property.rs` | find, name |
| `crates/droidlinuxd/src/main.rs` | idle_stop_deadline, session, pending_ops, ensure_gpu_allocator, spawn_pending_tasks, ... |
| `crates/droidlinuxd/src/presenter.rs` | fd, msg, try_receive, fd, fence, ... |

## Entry Points

- `crates/droidlinuxd/src/main.rs::Daemon.handle_session_event`

## Connected Communities

- **droidlinux-runtime/src +2 dirs** (6 cross-edges)
- **droidlinux-sandbox/src · setup_mounts** (5 cross-edges)
- **droidlinux-runtime/src +1 dirs** (5 cross-edges)
- **vulkan/src +3 dirs** (2 cross-edges)
- **droidlinuxd/src · check_executable** (2 cross-edges)
- **server/src +2 dirs** (1 cross-edges)
- **droidlinuxd/src · DisplayFrameMessage** (1 cross-edges)
- **protocol/src · ioctl** (1 cross-edges)
- **droidlinux-runtime/src +3 dirs · close** (1 cross-edges)
- **droidlinuxd/src · run** (1 cross-edges)
- **droidlinux-runtime/src · HostNetworkPublisher** (1 cross-edges)
- **droidlinux-runtime/src · sync_installed_app_at** (1 cross-edges)
- **protocol/src +3 dirs · recv** (1 cross-edges)
- **droidlinux-sandbox/src · PropArea** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-759")
explore(operation:"context", task:"understand droidlinux-runtime/src +4 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlinuxd/src/main.rs::Daemon.handle_session_event"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
