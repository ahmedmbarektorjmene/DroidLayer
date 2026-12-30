---
name: gortex-example-gfxbench-1-dirs
description: "Work in the example/gfxbench +1 dirs area — 129 symbols across 6 files (97% cohesion)"
---

# example/gfxbench +1 dirs

129 symbols | 6 files | 97% cohesion

## When to Use

Use this skill when working on files in:
- `android/launcher/HostNetworkAgent.java`
- `tests/apk/gfx-bench/src/com/example/gfxbench/BenchView.java`
- `tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java`
- `tests/apk/gfx-bench/src/com/example/gfxbench/MainActivity.java`
- `tests/apk/gfx-bench/src/com/example/gfxbench/ResultLog.java`
- `tests/apk/gfx-bench/src/com/example/gfxbench/Stats.java`

## Key Files

| File | Symbols |
|------|---------|
| `android/launcher/HostNetworkAgent.java` | destination, iface, gateway, destination, content, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/BenchView.java` | h, frameIndex, draw, TAG, textPaint, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java` | renderThreadMain, mode, startRun, surfaceCreated, holder, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/MainActivity.java` | savedInstanceState, label, startBackground, ev, busy, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/ResultLog.java` | out, TAG, init, line, path, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/Stats.java` | max, add, Stats, summary, reset, ... |

## Entry Points

- `tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java::GlBenchView.renderThreadMain`

## Connected Communities

- **example/gfxbench** (2 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-779")
explore(operation:"context", task:"understand example/gfxbench +1 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java::GlBenchView.renderThreadMain"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
