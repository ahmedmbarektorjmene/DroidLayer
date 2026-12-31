---
name: gortex-droidlayer-cli-src-2-dirs
description: "Work in the droidlayer-cli/src +2 dirs area — 138 symbols across 3 files (88% cohesion)"
---

# droidlayer-cli/src +2 dirs

138 symbols | 3 files | 88% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlayer-cli/src/main.rs`
- `crates/droidlayer-runtime/src/apk.rs`
- `crates/droidlayer-sandbox/src/fuse.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlayer-cli/src/main.rs` | json, sub, cmd_apk, path, print_apk_info, ... |
| `crates/droidlayer-runtime/src/apk.rs` | enabled, data, has_launcher, idx, raw_value, ... |
| `crates/droidlayer-sandbox/src/fuse.rs` | reload_grants |

## Connected Communities

- **droidlayer-runtime/src +5 dirs** (11 cross-edges)
- **droidlayer-runtime/src +1 dirs · handle_client** (4 cross-edges)
- **droidlayer-runtime/src · value_at** (2 cross-edges)
- **droidlayer-sandbox/src · normalize** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-726")
explore(operation:"context", task:"understand droidlayer-cli/src +2 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
