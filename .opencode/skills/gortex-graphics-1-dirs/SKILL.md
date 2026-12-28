---
name: gortex-graphics-1-dirs
description: "Work in the graphics +1 dirs area — 121 symbols across 5 files (98% cohesion)"
---

# graphics +1 dirs

121 symbols | 5 files | 98% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/vulkan/tests/yuv_sample.c`
- `android/graphics/common.h`
- `android/graphics/composer_service.cpp`
- `android/graphics/graphics_hal_probe.cpp`
- `android/graphics/native_handle_aidl.h`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/vulkan/tests/yuv_sample.c` | NativeHandle |
| `android/graphics/common.h` | SharedMetadataPage |
| `android/graphics/composer_service.cpp` | getDisplayConnectionType, executeCommands, exportSignaled, badParameter, setAutoLowLatencyMode, ... |
| `android/graphics/graphics_hal_probe.cpp` | ProbeCallback, main, onSeamlessPossible, testAllocatorAndMapper, onVsync, ... |
| `android/graphics/native_handle_aidl.h` | dupFromAidl, toAidl, isAidlNativeHandleEmpty, makeFromAidl, makeToAidl, ... |

## Entry Points

- `android/graphics/graphics_hal_probe.cpp::testComposer`

## Connected Communities

- **graphics · publishRaw** (3 cross-edges)
- **graphics · readCbU32** (2 cross-edges)
- **graphics · allocate2** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-717")
explore(operation:"context", task:"understand graphics +1 dirs", format:"gcx")
relations(operation:"usages", target:{symbol:"android/graphics/graphics_hal_probe.cpp::testComposer"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
