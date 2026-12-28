---
name: gortex-example-gfxbench-1-dirs
description: "Work in the example/gfxbench +1 dirs area — 130 symbols across 6 files (98% cohesion)"
---

# example/gfxbench +1 dirs

130 symbols | 6 files | 98% cohesion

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
| `android/launcher/HostNetworkAgent.java` | parseConfig, destination, iface, iface, Override, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/BenchView.java` | primitives, start, BenchView.<init>, BenchView, lastFrameNs, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java` | stopRun, param, mode, context, label, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/MainActivity.java` | log, dumpFrameMetrics, ev, primitives, ms, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/ResultLog.java` | context, TAG, path, init, write, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/Stats.java` | count, summary, ns, sum, max, ... |

## Entry Points

- `tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java::GlBenchView.renderThreadMain`

## Connected Communities

- **example/gfxbench** (2 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-778")
explore(operation:"context", task:"understand example/gfxbench +1 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"tests/apk/gfx-bench/src/com/example/gfxbench/GlBenchView.java::GlBenchView.renderThreadMain"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
