---
name: gortex-graphics-2-dirs-serviceerror
description: "Work in the graphics +2 dirs · serviceError area — 122 symbols across 6 files (98% cohesion)"
---

# graphics +2 dirs · serviceError

122 symbols | 6 files | 98% cohesion

## When to Use

Use this skill when working on files in:
- `android/gpu/forward/vulkan/tests/yuv_sample.c`
- `android/graphics/common.h`
- `android/graphics/composer_service.cpp`
- `android/graphics/graphics_hal_probe.cpp`
- `android/graphics/native_handle_aidl.h`
- `android/input/droidlayer_input_bridge.c`

## Key Files

| File | Symbols |
|------|---------|
| `android/gpu/forward/vulkan/tests/yuv_sample.c` | NativeHandle |
| `android/graphics/common.h` | SharedMetadataPage |
| `android/graphics/composer_service.cpp` | monotonicNowNs, clearBootDisplayConfig, CbInfo, createLayer, operator=, ... |
| `android/graphics/graphics_hal_probe.cpp` | ProbeCallback, onVsync, connectAllocator, main, onVsyncPeriodTimingChanged, ... |
| `android/graphics/native_handle_aidl.h` | makeToAidl, isAidlNativeHandleEmpty, toAidl, fromAidl, dupFromAidl, ... |
| `android/input/droidlayer_input_bridge.c` | timespec |

## Entry Points

- `android/graphics/graphics_hal_probe.cpp::testComposer`

## Connected Communities

- **graphics +1 dirs** (3 cross-edges)
- **graphics · readCbU32** (2 cross-edges)
- **graphics · allocate2** (1 cross-edges)

## How to Explore

```
analyze(operation:"communities", id:"community-710")
explore(operation:"context", task:"understand graphics +2 dirs · serviceError", format:"gcx")
relations(operation:"usages", target:{symbol:"android/graphics/graphics_hal_probe.cpp::testComposer"}, format:"gcx")
```

_`format: "gcx"` returns the [GCX1 compact wire format](../../docs/wire-format.md) — round-trippable, ~27% fewer tokens than JSON. Drop it for JSON output; agents using `@gortex/wire` or the Go `github.com/gortexhq/gcx-go` package decode either._
