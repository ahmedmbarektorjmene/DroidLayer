---
name: gortex-droidlinux-cli-src-1-dirs
description: "Work in the droidlinux-cli/src +1 dirs area — 123 symbols across 2 files (88% cohesion)"
---

# droidlinux-cli/src +1 dirs

123 symbols | 2 files | 88% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlinux-cli/src/main.rs`
- `crates/droidlinux-runtime/src/apk.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlinux-cli/src/main.rs` | json, sub, print_apk_info, cmd_apk, path, ... |
| `crates/droidlinux-runtime/src/apk.rs` | s, strings, signature_schemes, as_string, version_name, ... |

## Connected Communities

- **droidlinux-runtime/src +4 dirs** (11 cross-edges)
- **droidlinux-runtime/src +3 dirs · close** (3 cross-edges)
- **droidlinux-runtime/src · value_at** (2 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-730")
explore(operation:"context", task:"understand droidlinux-cli/src +1 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
