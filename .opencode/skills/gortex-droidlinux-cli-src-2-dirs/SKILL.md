---
name: gortex-droidlinux-cli-src-2-dirs
description: "Work in the droidlinux-cli/src +2 dirs area — 138 symbols across 3 files (88% cohesion)"
---

# droidlinux-cli/src +2 dirs

138 symbols | 3 files | 88% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlinux-cli/src/main.rs`
- `crates/droidlinux-runtime/src/apk.rs`
- `crates/droidlinux-sandbox/src/fuse.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlinux-cli/src/main.rs` | json, sub, cmd_apk, path, print_apk_info, ... |
| `crates/droidlinux-runtime/src/apk.rs` | enabled, data, has_launcher, idx, raw_value, ... |
| `crates/droidlinux-sandbox/src/fuse.rs` | reload_grants |

## Connected Communities

- **droidlinux-runtime/src +5 dirs** (11 cross-edges)
- **droidlinux-runtime/src +1 dirs · handle_client** (4 cross-edges)
- **droidlinux-runtime/src · value_at** (2 cross-edges)
- **droidlinux-sandbox/src · normalize** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-726")
explore(operation:"context", task:"understand droidlinux-cli/src +2 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
