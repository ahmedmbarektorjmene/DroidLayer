# Phase 1 experiment index

| Experiment | Verdict | Formal evidence |
|---|---|---|
| A — Bionic execution | PASS | [01-bionic-execution.md](01-bionic-execution.md), [logs/a-bionic-smoke.log](logs/a-bionic-smoke.log) |
| B — Genuine Android 17 ART + original DEX | PASS (with `-Xgc:CMC` requirement) | [02-art.md](02-art.md), [logs/b-art-default.log](logs/b-art-default.log), [logs/b-art-int.log](logs/b-art-int.log) |
| C — AOSP Binder over host kernel Rust Binder | PASS (experiment-only secctx/SELinux shims) | [03-binder.md](03-binder.md), [logs/c-binder.log](logs/c-binder.log) |
| D — Framework bootstrap | **PARTIAL / GATE NOT PASSED** (blocked on SurfaceFlinger/graphics HAL route; AMS/Power/Lights reached) | [04-framework-bootstrap.md](04-framework-bootstrap.md), [logs/d-summary.log](logs/d-summary.log), [logs/d-harness.log](logs/d-harness.log), [logs/d-logd.raw.log](logs/d-logd.raw.log) |
| E — Wayland vertical slice | PASS | [05-wayland-vertical-slice.md](05-wayland-vertical-slice.md), [logs/e-bridge.log](logs/e-bridge.log), [logs/e-guest.log](logs/e-guest.log), [logs/e-kwin.log](logs/e-kwin.log), [logs/e-screenshot.png](logs/e-screenshot.png) |
| F — App sandbox | PASS (residual risks documented) | [06-sandbox.md](06-sandbox.md), [logs/f-sandbox-10000.log](logs/f-sandbox-10000.log), [logs/f-sandbox-10001.log](logs/f-sandbox-10001.log) |

Reproduction scripts: `experiments/phase1/scripts/` (start with `prepare-payload.sh`, `build-host.sh`, `build-guest.sh`, then `run-experiment-a.sh` … `run-experiment-f.sh`).

All formal runs used the official Google Android 17 SDK x86_64 system image (rev 6, build `CE2A.260420.051.A3`) as prebuilt binary payload, with source inspection against pinned AOSP tag `android-17.0.0_r2`; no locally built full AOSP tree was produced. See `../report.md`.
