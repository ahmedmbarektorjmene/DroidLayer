---
name: gortex-launcher-1-dirs
description: "Work in the launcher +1 dirs area — 168 symbols across 4 files (98% cohesion)"
---

# launcher +1 dirs

168 symbols | 4 files | 98% cohesion

## When to Use

Use this skill when working on files in:
- `android/launcher/DroidLayerSink.java`
- `android/launcher/DroidLayerWindowManager.java`
- `scripts/build-graphics-hal.sh`
- `scripts/install-system.sh`

## Key Files

| File | Symbols |
|------|---------|
| `android/launcher/DroidLayerSink.java` | seq, height, handle, path, create, ... |
| `android/launcher/DroidLayerWindowManager.java` | reader, sStarted, parseCfg, invoke, sServerSocket, ... |
| `scripts/build-graphics-hal.sh` | stage |
| `scripts/install-system.sh` | install_atomic |

## How to Explore

```
analyze(operation:"communities", id:"community-717")
explore(operation:"context", task:"understand launcher +1 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
