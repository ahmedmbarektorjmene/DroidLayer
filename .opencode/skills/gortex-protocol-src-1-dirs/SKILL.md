---
name: gortex-protocol-src-1-dirs
description: "Work in the protocol/src +1 dirs area — 157 symbols across 2 files (87% cohesion)"
---

# protocol/src +1 dirs

157 symbols | 2 files | 87% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/protocol/src/sys.rs`
- `crates/droidlinuxd/src/presenter.rs`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/protocol/src/sys.rs` | handle, destroy |
| `crates/droidlinuxd/src/presenter.rs` | pointer_surface_y, input_path, decoration_manager, presented_width, toplevel, ... |

## Connected Communities

- **protocol/src · ioctl** (4 cross-edges)
- **droidlinux-sandbox/src +2 dirs · close** (4 cross-edges)
- **server/src +2 dirs** (2 cross-edges)
- **droidlinuxd/src · run** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-767")
explore(operation:"context", task:"understand protocol/src +1 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
