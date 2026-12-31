---
name: gortex-droidlayer-cli-src-1-dirs
description: "Work in the droidlayer-cli/src +1 dirs area — 123 symbols across 2 files (88% cohesion)"
---

# droidlayer-cli/src +1 dirs

123 symbols | 2 files | 88% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlayer-cli/src/main.rs`
- `crates/droidlayer-runtime/src/apk.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlayer-cli/src/main.rs` | json, sub, print_apk_info, cmd_apk, path, ... |
| `crates/droidlayer-runtime/src/apk.rs` | s, strings, signature_schemes, as_string, version_name, ... |

## Connected Communities

- **droidlayer-runtime/src +4 dirs** (11 cross-edges)
- **droidlayer-runtime/src +3 dirs · close** (3 cross-edges)
- **droidlayer-runtime/src · value_at** (2 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-730")
explore(operation:"context", task:"understand droidlayer-cli/src +1 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
