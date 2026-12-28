---
name: gortex-droidlinux-runtime-src-2-dirs
description: "Work in the droidlinux-runtime/src +2 dirs area — 90 symbols across 5 files (84% cohesion)"
---

# droidlinux-runtime/src +2 dirs

90 symbols | 5 files | 84% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlinux-cli/src/main.rs`
- `crates/droidlinux-runtime/src/config.rs`
- `crates/droidlinux-runtime/src/control.rs`
- `crates/droidlinux-runtime/src/layout.rs`
- `crates/droidlinuxd/src/main.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlinux-cli/src/main.rs` | usage, label, resolve_path, report_operation, path, ... |
| `crates/droidlinux-runtime/src/config.rs` | graphics, bundle, daemon, tag, path, ... |
| `crates/droidlinux-runtime/src/control.rs` | layout, ControlRequest, request, send_request, activity, ... |
| `crates/droidlinux-runtime/src/layout.rs` | cfg, socket_path, ensure, session_log, data_dir, ... |
| `crates/droidlinuxd/src/main.rs` | now_ms, level, path, file, msg, ... |

## Entry Points

- `crates/droidlinux-cli/src/main.rs::main`
- `crates/droidlinuxd/src/main.rs::main`
- `crates/droidlinux-runtime/src/config.rs::initial_config_renders_and_reloads_with_system_tasks`
- `crates/droidlinux-runtime/src/config.rs::loads_relative_paths_and_validates_tasks`
- `crates/droidlinux-runtime/src/control.rs::control_requests_use_stable_tagged_encoding`

## Connected Communities

- **droidlinux-runtime/src +4 dirs** (6 cross-edges)
- **droidlinux-runtime/src +3 dirs · close** (3 cross-edges)
- **vulkan/src +3 dirs** (3 cross-edges)
- **droidlinux-cli/src +1 dirs** (2 cross-edges)
- **droidlinux-runtime/src +3 dirs · Debug** (2 cross-edges)
- **droidlinux-runtime/src · xdg_dir** (2 cross-edges)
- **droidlinux-runtime/src · run** (1 cross-edges)
- **droidlinux-sandbox/src +2 dirs** (1 cross-edges)
- **droidlinux-runtime/src · InstanceLock** (1 cross-edges)
- **droidlinux-runtime/src · rejects_wrong_android_or_schema…** (1 cross-edges)
- **droidlinux-runtime/src · HostNetworkPublisher** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-728")
explore(operation:"context", task:"understand droidlinux-runtime/src +2 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlinux-cli/src/main.rs::main"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
