---
name: gortex-server-src-patch-chain
description: "Work in the server/src · patch_chain area — 1637 symbols across 2 files (86% cohesion)"
---

# server/src · patch_chain

1637 symbols | 2 files | 86% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/server/src/generated.rs`
- `android/gpu/forward/server/src/rt.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/server/src/generated.rs` | s, s, patch_VkExportMemoryAllocateInfo, p, s, ... |
| `android/gpu/forward/server/src/rt.rs` | imported, host_memory, devices, gipa, foreign_family, ... |

## Connected Communities

- **server/src +2 dirs** (138 cross-edges)
- **gpu/forward · load_instance** (1 cross-edges)
- **protocol/src +3 dirs** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-223")
explore(operation:"context", task:"understand server/src · patch_chain", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
