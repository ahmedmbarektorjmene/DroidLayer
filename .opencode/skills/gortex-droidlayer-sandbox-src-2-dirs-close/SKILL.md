---
name: gortex-droidlayer-sandbox-src-2-dirs-close
description: "Work in the droidlayer-sandbox/src +2 dirs · close area — 112 symbols across 5 files (75% cohesion)"
---

# droidlayer-sandbox/src +2 dirs · close

112 symbols | 5 files | 75% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/vulkan/src/android.rs`
- `crates/droidlayer-runtime/src/network.rs`
- `crates/droidlayer-sandbox/src/fuse.rs`
- `crates/droidlayer-sandbox/src/lib.rs`
- `crates/droidlayer-sandbox/src/session.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/vulkan/src/android.rs` | HwDevice, module, get_instance_proc_addr, open, tag, ... |
| `crates/droidlayer-runtime/src/network.rs` | interface_up, name, name, interface_mtu |
| `crates/droidlayer-sandbox/src/fuse.rs` | root_fd, ensure_android_dirs, mountpoint, mount_host_home, host_home, ... |
| `crates/droidlayer-sandbox/src/lib.rs` | env, boot_properties, shared_home, SandboxSpec, graphics_sockets, ... |
| `crates/droidlayer-sandbox/src/session.rs` | running, run_session, map_is_single_self, spec, drop, ... |

## Entry Points

- `crates/droidlayer-sandbox/src/session.rs::run_session`
- `crates/droidlayer-sandbox/src/session.rs::spawn_task`

## Connected Communities

- **droidlayer-sandbox/src · setup_mounts** (9 cross-edges)
- **droidlayer-sandbox/src · reply_error** (5 cross-edges)
- **gpu/forward · VkImageCreateInfo** (4 cross-edges)
- **droidlayer-runtime/src +1 dirs · handle_client** (4 cross-edges)
- **gpu/forward · put** (2 cross-edges)
- **droidlayer-sandbox/src · run_supervisor** (2 cross-edges)
- **droidlayer-sandbox/src · create** (2 cross-edges)
- **droidlayer-sandbox/src +2 dirs · validates_property_names_values…** (2 cross-edges)
- **gpu/forward · Fns** (1 cross-edges)
- **server/src +4 dirs** (1 cross-edges)
- **droidlayer-runtime/src +5 dirs** (1 cross-edges)
- **droidlayer-sandbox/src · normalize** (1 cross-edges)
- **droidlayer-sandbox/src · install_maps** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-755")
explore(operation:"context", task:"understand droidlayer-sandbox/src +2 dirs · close", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlayer-sandbox/src/session.rs::run_session"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
