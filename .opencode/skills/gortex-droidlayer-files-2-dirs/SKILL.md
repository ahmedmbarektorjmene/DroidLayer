---
name: gortex-droidlayer-files-2-dirs
description: "Work in the droidlayer/files +2 dirs area — 191 symbols across 5 files (98% cohesion)"
---

# droidlayer/files +2 dirs

191 symbols | 5 files | 98% cohesion

## When to Use

Use this skill when working on files in:
- `android/files/src/com/droidlayer/files/FilesProvider.java`
- `android/files/src/com/droidlayer/files/PickerActivity.java`
- `android/files/src/com/droidlayer/files/PortalClient.java`
- `android/fstest/src/com/droidlayer/files/FsTestActivity.java`
- `tests/apk/gfx-bench/src/com/example/gfxbench/MainActivity.java`

## Key Files

| File | Symbols |
|------|---------|
| `android/files/src/com/droidlayer/files/FilesProvider.java` | pathForDocumentId, uri, values, checked, mode, ... |
| `android/files/src/com/droidlayer/files/PickerActivity.java` | PickerActivity, mode, buildResult, savedInstanceState, TAG, ... |
| `android/files/src/com/droidlayer/files/PortalClient.java` | SOCKET, request, list, stat, send, ... |
| `android/fstest/src/com/droidlayer/files/FsTestActivity.java` | TestBody$anon@129, testPortalBroker, mediaCollection, pass, FsTestActivity, ... |
| `tests/apk/gfx-bench/src/com/example/gfxbench/MainActivity.java` | ThrowingRunnable |

## How to Explore

```
analyze(operation:"communities", id:"community-0")
explore(operation:"context", task:"understand droidlayer/files +2 dirs", format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
