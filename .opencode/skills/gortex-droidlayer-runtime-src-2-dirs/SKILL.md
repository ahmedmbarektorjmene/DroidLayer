---
name: gortex-droidlayer-runtime-src-2-dirs
description: "Work in the droidlayer-runtime/src +2 dirs area — 90 symbols across 5 files (84% cohesion)"
---

# droidlayer-runtime/src +2 dirs

90 symbols | 5 files | 84% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlayer-cli/src/main.rs`
- `crates/droidlayer-runtime/src/config.rs`
- `crates/droidlayer-runtime/src/control.rs`
- `crates/droidlayer-runtime/src/layout.rs`
- `crates/droidlayerd/src/main.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlayer-cli/src/main.rs` | usage, label, resolve_path, report_operation, path, ... |
| `crates/droidlayer-runtime/src/config.rs` | graphics, bundle, daemon, tag, path, ... |
| `crates/droidlayer-runtime/src/control.rs` | layout, ControlRequest, request, send_request, activity, ... |
| `crates/droidlayer-runtime/src/layout.rs` | cfg, socket_path, ensure, session_log, data_dir, ... |
| `crates/droidlayerd/src/main.rs` | now_ms, level, path, file, msg, ... |

## Entry Points

- `crates/droidlayer-cli/src/main.rs::main`
- `crates/droidlayerd/src/main.rs::main`
- `crates/droidlayer-runtime/src/config.rs::initial_config_renders_and_reloads_with_system_tasks`
- `crates/droidlayer-runtime/src/config.rs::loads_relative_paths_and_validates_tasks`
- `crates/droidlayer-runtime/src/control.rs::control_requests_use_stable_tagged_encoding`

## Connected Communities

- **droidlayer-runtime/src +4 dirs** (6 cross-edges)
- **droidlayer-runtime/src +3 dirs · close** (3 cross-edges)
- **vulkan/src +3 dirs** (3 cross-edges)
- **droidlayer-cli/src +1 dirs** (2 cross-edges)
- **droidlayer-runtime/src +3 dirs · Debug** (2 cross-edges)
- **droidlayer-runtime/src · xdg_dir** (2 cross-edges)
- **droidlayer-runtime/src · run** (1 cross-edges)
- **droidlayer-sandbox/src +2 dirs** (1 cross-edges)
- **droidlayer-runtime/src · InstanceLock** (1 cross-edges)
- **droidlayer-runtime/src · rejects_wrong_android_or_schema…** (1 cross-edges)
- **droidlayer-runtime/src · HostNetworkPublisher** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-728")
explore(operation:"context", task:"understand droidlayer-runtime/src +2 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlayer-cli/src/main.rs::main"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
