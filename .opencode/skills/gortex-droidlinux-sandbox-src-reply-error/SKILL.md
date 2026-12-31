---
name: gortex-droidlinux-sandbox-src-reply-error
description: "Work in the droidlinux-sandbox/src · reply_error area — 242 symbols across 2 files (94% cohesion)"
---

# droidlinux-sandbox/src · reply_error

242 symbols | 2 files | 94% cohesion

## When to Use

Use this skill when working on files in:
- `crates/droidlinux-sandbox/src/fuse.rs`
- `crates/droidlinux-sandbox/src/property.rs`

## Key Files

| File | Symbols |
|------|---------|
| `crates/droidlinux-sandbox/src/fuse.rs` | as_bytes, hdr, uid, OpenHow, valid_name, ... |
| `crates/droidlinux-sandbox/src/property.rs` | name, value, write_v2_request, socket |

## Entry Points

- `crates/droidlinux-sandbox/src/fuse.rs::policy_blocks_arbitrary_home_paths_for_apps`

## Connected Communities

- **droidlinux-sandbox/src +2 dirs · close** (5 cross-edges)
- **droidlinux-runtime/src +1 dirs · handle_client** (1 cross-edges)
- **server/src +2 dirs** (1 cross-edges)
- **droidlinux-cli/src +2 dirs** (1 cross-edges)
- **droidlinux-sandbox/src · normalize** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-743")
explore(operation:"context", task:"understand droidlinux-sandbox/src · reply_error", format:"gcx")
relations(operation:"usages", target:{symbol:"crates/droidlinux-sandbox/src/fuse.rs::policy_blocks_arbitrary_home_paths_for_apps"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
