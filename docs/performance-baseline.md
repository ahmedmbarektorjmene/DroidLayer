# Performance baseline and dependency audit

This report records the clean Phase 1 baseline gathered before changing any
startup or service behavior. The benchmark helper is
[`scripts/perf-baseline.py`](../scripts/perf-baseline.py); it reads
`/proc/<pid>/smaps_rollup` for PSS/USS/shared/swap accounting, walks the
`droidlinuxd` process tree, and recognizes the guest boot milestone through
`nsenter ... /system/bin/getprop sys.boot_completed`.

## Method and environment

- Host: Linux desktop, KWin Wayland (`WAYLAND_DISPLAY=wayland-1`,
  `XDG_RUNTIME_DIR=/run/user/1000`), NVIDIA GTX 1650, debug build of the
  workspace, installed bundle at `/opt/droidlinux` with Googlebook identity,
  GApps overlay, host-networking patches and desktop shortcuts.
- Android session: genuine Android 17 x86_64 bundle, 33 configured service tasks
  started directly by `droidlinuxd` (no Android init), 3 sandbox helper
  processes, plus all Zygote children started by `system_server`.
- Measurements were taken after a graceful `droidlinux shutdown` verified zero
  remaining `droidlinux`/guest processes, followed by a single cold start with
  no manually launched apps. F-Droid and the GApps packages are already
  installed and their own boot receivers start processes during boot, so this is
  "no app window open", not an empty Android image.

Commands used:

```sh
scripts/perf-baseline.py snapshot --json /tmp/snapshot.json
scripts/perf-baseline.py shutdown --cli target/debug/droidlinux --timeout 25
scripts/perf-baseline.py cold-start --daemon ./target/debug/droidlinuxd \
  --json /tmp/cold.json --log /tmp/cold.log --timeout 120 --settle 5
scripts/perf-baseline.py launch org.fdroid.fdroid --json /tmp/launch.json
```

## Startup milestones (clean cold start)

| Milestone | Time from daemon spawn |
|---|---:|
| Daemon control socket ready | 0.101 s |
| State file visible with daemon PID | 0.301 s |
| Sandbox session reported running | 0.402 s |
| Guest `sys.boot_completed=1` | 11.501 s |

Daemon log evidence: all 33 configured tasks were requested within ~130 ms of
the session becoming ready (`1798362927614` to `1798362927737`). The
`system_server` task was spawned at the end of that burst, and the remaining
11.1 s was genuine Android framework startup.

The framework sets `sys.boot_completed` before boot-completed broadcast work
finishes. On this boot the `BOOT_COMPLETED` broadcast began at 09:15:39 and
finished at 09:16:03 (24 s) with `receiversSize: 58`; `com.android.phone` and
`com.android.bluetooth` entered persistent restart loops and Vending spawned
additional `:quick_launch` and `:instant_app_installer` processes several
seconds after `sys.boot_completed`. The session therefore keeps changing for
~25 s after the boot milestone and does not settle to a small idle set.

## Memory and process baseline

At +5 s after `sys.boot_completed=1` (cold-start capture):

- 91 processes, 9791.8 MB RSS,
  **2014.6 MB PSS**,
  **1513.0 MB USS**, 0 MB swap.

After the remaining boot broadcasts and background spaws settle (inventory
capture used for the process table below):

- 93 processes, 10063.1 MB RSS,
  **1884.5 MB PSS**,
  **1381.1 MB USS**, 40.2 MB swap.

RSS double-counts shared pages heavily (the ~10 GB figure is not physical RAM
usage); PSS is the useful whole-tree number and USS is private memory.

### Breakdown by process group

| Group | Processes | RSS MB | PSS MB | USS MB | Swap MB |
|---|---:|---:|---:|---:|---:|
| android-core | 30 | 879.4 | 347.6 | 292.6 | 0.0 |
| daemon | 1 | 6.2 | 4.1 | 4.0 | 0.2 |
| gpu-allocator | 1 | 85.8 | 18.5 | 9.3 | 13.3 |
| gpu-child | 8 | 782.1 | 347.7 | 280.1 | 25.8 |
| gpu-listener | 1 | 3.0 | 0.1 | 0.0 | 0.2 |
| input-bridge | 1 | 162.2 | 49.2 | 39.8 | 0.0 |
| sandbox | 3 | 10.1 | 3.2 | 1.6 | 0.3 |
| zygote-child | 48 | 8134.4 | 1114.0 | 753.6 | 0.4 |
| **Total** | **93** | **10063.1** | **1884.5** | **1381.1** | **40.2** |

Key observations:

- `system_server` alone is ~220.3 MB PSS.
- The 7–8 GPU server fork children account for
  347.7 MB PSS
  (782.1 MB RSS overcounted), while the
  parent listener is only 0.1 MB
  PSS and the allocator 18.5 MB PSS.
- `droidlinuxd` itself is 4.1 MB PSS
  (6.2 MB RSS).
- The input bridge JVM is 49.2 MB
  PSS; the three sandbox helper processes are 3.2 MB PSS total.
- Zygote children (48 processes) dominate at
  1114.0 MB PSS. Most are boot
  receivers or providers from packages not needed for running requested apps
  (see audit below), plus GApps and the user-installed F-Droid.

### Warm app-launch baseline

F-Droid was already running from its boot receiver. Launching it with the CLI
had an `ActivityManager` WARM start:

- CLI request-to-reply: **1.093 s**
- Presenter process visible: **1.338 s**
- `TotalTime: 985 ms` reported by `cmd activity start-activity -W`
- Process PSS before/after: 1878.3 MB ->
  1975.9 MB; presenter and an
  additional GPU connection child added ~97.6 MB PSS.

Closing a presenter currently only force-stops that app package; the Android
session and GPU daemons stay alive.

## Startup dependency audit

### Process start reasons from the clean boot log

The following entries were emitted by `ActivityManager` during the clean boot
(`Start proc <guest pid>:<process>/<user> for <reason>`). The list is the direct
evidence for which packages caused Zygote forks; repeated `com.android.phone`
and `com.android.bluetooth` restarts were collapsed in the analysis below.

| Time | Guest PID | Process | Start trigger |
|---:|---:|---|---|
| 12-27 09:15:37.298 | 502 | com.android.systemui | bound-service {com.android.systemui/com.android.systemui.wallpapers.ImageWallpaper} |
| 12-27 09:15:37.393 | 529 | com.android.networkstack.process | bound-service {com.android.networkstack/com.android.server.NetworkStackService} |
| 12-27 09:15:37.453 | 540 | com.android.bluetooth | bound-service {com.android.bluetooth/com.android.bluetooth.btservice.AdapterService} |
| 12-27 09:15:37.466 | 561 | com.android.se | added application com.android.se |
| 12-27 09:15:37.478 | 566 | com.android.phone | added application com.android.phone |
| 12-27 09:15:37.488 | 576 | com.android.settings | top-activity {com.android.settings/com.android.settings.FallbackHome} |
| 12-27 09:15:37.683 | 637 | com.android.permissioncontroller | broadcast {com.android.permissioncontroller/com.android.permissioncontroller.privacysources.SafetyCenterReceiver} |
| 12-27 09:15:37.968 | 676 | com.android.launcher3 | bound-service {com.android.launcher3/com.android.quickstep.TouchInteractionService} |
| 12-27 09:15:38.584 | 761 | com.android.inputmethod.latin | bound-service {com.android.inputmethod.latin/com.android.inputmethod.latin.LatinIME} |
| 12-27 09:15:38.678 | 794 | android.ext.services | on-hold |
| 12-27 09:15:38.690 | 805 | com.google.android.gms.persistent | broadcast {com.google.android.gms/com.google.android.gms.chimera.GmsIntentOperationService$PersistentTrustedReceiver} |
| 12-27 09:15:39.097 | 880 | com.android.printspooler | bound-service {com.android.printspooler/com.android.printspooler.model.PrintSpoolerService} |
| 12-27 09:15:39.115 | 884 | com.android.emulator.multidisplay | added application com.android.emulator.multidisplay |
| 12-27 09:15:39.182 | 915 | com.android.keychain | bound-service {com.android.keychain/com.android.keychain.KeyChainService} |
| 12-27 09:15:39.255 | 937 | android.process.acore | content provider {com.android.providers.contacts/com.android.providers.contacts.CallLogProvider} |
| 12-27 09:15:39.273 | 951 | android.process.media | content provider {com.android.providers.downloads/com.android.providers.downloads.DownloadProvider} |
| 12-27 09:15:39.614 | 985 | com.google.android.gms | started-service {com.google.android.gms/com.google.android.gms.chimera.GmsIntentOperationService} |
| 12-27 09:15:39.948 | 1030 | com.android.contacts | content provider {com.android.contacts/com.android.contacts.sdn.SdnProvider} |
| 12-27 09:15:40.012 | 1058 | com.android.quicksearchbox | broadcast {com.android.quicksearchbox/com.android.quicksearchbox.SearchWidgetProvider} |
| 12-27 09:15:40.069 | 1083 | com.android.traceur | broadcast {com.android.traceur/com.android.traceur.Receiver} |
| 12-27 09:15:40.142 | 1104 | .adservices | broadcast {android.ext.services/com.android.adservices.service.common.AdExtBootCompletedReceiver} |
| 12-27 09:15:40.216 | 1120 | com.android.calendar | broadcast {com.android.calendar/com.android.calendar.alerts.AlertReceiver} |
| 12-27 09:15:40.281 | 1139 | com.android.camera2 | broadcast {com.android.camera2/com.android.camera.SetActivitiesCameraReceiver} |
| 12-27 09:15:40.362 | 1159 | com.android.vending | bound-service {com.android.vending/com.google.android.finsky.contentfilterui.ContentFiltersService} |
| 12-27 09:15:40.382 | 1168 | com.android.cellbroadcastreceiver.module | broadcast {com.android.cellbroadcastreceiver.module/com.android.cellbroadcastreceiver.CellBroadcastReceiver} |
| 12-27 09:15:40.473 | 1206 | com.android.devicediagnostics | broadcast {com.android.devicediagnostics/com.android.devicediagnostics.BootCompleteReceiver} |
| 12-27 09:15:40.491 | 1214 | com.android.cellbroadcastreceiver | content provider {com.android.cellbroadcastreceiver/com.android.cellbroadcastreceiver.LegacyCellBroadcastContentProvider} |
| 12-27 09:15:40.556 | 1233 | com.android.dynsystem | broadcast {com.android.dynsystem/com.android.dynsystem.BootCompletedReceiver} |
| 12-27 09:15:40.625 | 1254 | com.android.federatedcompute.services | broadcast {com.android.federatedcompute.services/com.android.federatedcompute.services.FederatedComputeBroadcastReceiver} |
| 12-27 09:15:40.638 | 1256 | com.android.dynsystem:dynsystem | started-service {com.android.dynsystem/com.android.dynsystem.DynamicSystemInstallationService} |
| 12-27 09:15:40.741 | 1294 | com.android.healthconnect.controller | broadcast {com.android.healthconnect.controller/com.android.healthconnect.controller.safetycenter.SafetySourceBroadcastReceiver} |
| 12-27 09:15:40.846 | 1314 | com.android.imsserviceentitlement | broadcast {com.android.imsserviceentitlement/com.android.imsserviceentitlement.fcm.FcmRegistrationReceiver} |
| 12-27 09:15:40.991 | 1357 | com.android.managedprovisioning | broadcast {com.android.managedprovisioning/com.android.managedprovisioning.BootReminder} |
| 12-27 09:15:41.132 | 1401 | com.android.messaging | broadcast {com.android.messaging/com.android.messaging.receiver.BootAndPackageReplacedReceiver} |
| 12-27 09:15:41.145 | 1413 | com.android.adservices.api | bound-service {com.android.adservices.api/com.android.adservices.common.AdServicesCommonService} |
| 12-27 09:15:41.272 | 1442 | com.android.ondevicepersonalization.services | broadcast {com.android.ondevicepersonalization.services/com.android.ondevicepersonalization.services.OnDevicePersonalizationBroadcastReceiver} |
| 12-27 09:15:41.288 | 1447 | com.android.vending:background | bound-service {com.android.vending/com.google.frameworks.client.data.android.server.play.BackgroundProcessEndpointService} |
| 12-27 09:15:41.394 | 1483 | com.android.packageinstaller | broadcast {com.android.packageinstaller/com.android.packageinstaller.common.TemporaryFileManager} |
| 12-27 09:15:41.448 | 1506 | com.google.android.gms.unstable | bound-service {com.google.android.gms/com.google.android.gms.droidguard.DroidGuardService} |
| 12-27 09:15:41.462 | 1510 | com.android.providers.calendar | broadcast {com.android.providers.calendar/com.android.providers.calendar.CalendarReceiver} |
| 12-27 09:15:41.575 | 1560 | com.android.providers.media.module | broadcast {com.android.providers.media.module/com.android.providers.media.MediaReceiver} |
| 12-27 09:15:41.956 | 1658 | com.android.rkpdapp | broadcast {com.android.rkpdapp/com.android.rkpdapp.BootReceiver} |
| 12-27 09:15:42.067 | 1679 | com.android.shell | broadcast {com.android.shell/com.android.shell.HeapDumpReceiver} |
| 12-27 09:15:42.129 | 1685 | com.android.localtransport | bound-service {com.android.localtransport/com.android.localtransport.LocalTransportService} |
| 12-27 09:15:42.348 | 1724 | com.android.statementservice | broadcast {com.android.statementservice/com.android.statementservice.domain.BootCompletedReceiver} |
| 12-27 09:15:42.436 | 1740 | org.fdroid.fdroid | broadcast {org.fdroid.fdroid/androidx.work.impl.background.systemalarm.RescheduleReceiver} |
| 12-27 09:15:42.849 | 1790 | com.android.photopicker | broadcast {com.android.photopicker/com.android.photopicker.PhotopickerDeviceConfigReceiver} |
| 12-27 09:15:46.051 | 1940 | com.android.vending:quick_launch | bound-service {com.android.vending/com.google.frameworks.client.data.android.server.play.QuickLaunchProcessEndpointService} |
| 12-27 09:15:46.602 | 2004 | com.android.bluetooth | bound-service {com.android.bluetooth/com.android.bluetooth.btservice.AdapterService} |
| 12-27 09:15:47.459 | 2044 | com.android.vending:instant_app_installer | bound-service {com.android.vending/com.google.android.finsky.instantapps.statussync.EnabledStatusSyncService} |
| 12-27 09:15:47.924 | 2100 | com.android.phone | restart com.android.phone |
| 12-27 09:15:52.612 | 2289 | com.android.phone | restart com.android.phone |
| 12-27 09:15:58.613 | 2428 | com.android.bluetooth | bound-service {com.android.bluetooth/com.android.bluetooth.btservice.AdapterService} |
| 12-27 09:16:03.026 | 2501 | com.android.phone | restart com.android.phone |
| 12-27 09:16:07.720 | 2576 | com.android.phone | restart com.android.phone |
| 12-27 09:16:14.633 | 2669 | com.android.bluetooth | bound-service {com.android.bluetooth/com.android.bluetooth.btservice.AdapterService} |
| 12-27 09:16:18.092 | 2728 | com.android.phone | restart com.android.phone |
| 12-27 09:16:22.785 | 2804 | com.android.phone | restart com.android.phone |
| 12-27 09:16:33.151 | 2929 | com.android.phone | restart com.android.phone |
| 12-27 09:16:37.874 | 2997 | com.android.phone | restart com.android.phone |
| 12-27 09:16:48.209 | 3125 | com.android.phone | restart com.android.phone |

### Key findings

1. **Eager lifecycle:** `crates/droidlinuxd/src/main.rs::run()` calls
   `ensure_gpu_daemon()` and `start_session()` unconditionally at daemon
   start. There is no demand-driven start and no idle-session timeout.
2. **No auto-stop after last app:** `reap_presenter()` runs an
   `activity force-stop <package>` for the closed app, but leaves the session,
   all other Zygote children, and both GPU daemons running. The daemon only
   tears them down on explicit shutdown.
3. **Hardcoded sleeps:** the default config starts
   `keystore2` as `sh -c "sleep 1; exec /system/bin/keystore2 ..."` and
   `surfaceflinger` as `sh -c "sleep 2; exec /system/bin/surfaceflinger"`.
   All 33 tasks are otherwise spawned in one burst at session-ready time; there
   is no dependency/readiness graph.
4. **GPU server fork cost:** `android/gpu/forward/server/src/main.rs` forks a
   server child per client connection, and every child re-opens host graphics
   driver state. Each child is ~16–73 MB PSS at export-settled state; total GPU
   children grow linearly with client connections. The listener itself is
   essentially free.
5. **GApps and emulator leftovers:** `com.android.emulator.multidisplay`
   (`/system_ext/priv-app/MultiDisplayProvider`) is marked `PERSISTENT`,
   starts on boot, and floods logs with `Error opening multidisplay pipe -19`
   because no emulator multidisplay pipe exists. It has no desktop-app purpose.
   `com.android.phone` and `com.android.bluetooth` repeatedly crash/restart
   (~every 5 s) because Bluetooth/telephony backends are absent; both features
   are not required. Vending launches multiple processes at boot even when Play
   Store is only expected to be used interactively.
6. **Many boot receivers start user apps that were never requested:** Calendar,
   Contacts, Camera2, Messaging, QuickSearchBox, DeskClock (provider), Photos/
   Photopicker, Traceur, DeviceDiagnostics, FederatedCompute, HealthConnect,
   AdServices, OnDevicePersonalization, IMS entitlement, cell broadcast,
   dynamic system, print spooler, managed provisioning, statement service,
   and F-Droid's WorkManager reschedule receiver each fork a ~130–190 MB RSS
   process (4–22 MB PSS after shared-page accounting). None of these are
   required to display a requested app window.

### Candidate removal / deferral matrix (evidence-based)

| Package / component | Why it starts | Needed for genuine Android 17 + native Wayland apps? | Disposition |
|---|---|---|---|
| `com.android.emulator.multidisplay` | PERSISTENT + BOOT_COMPLETED receiver; emulator-only pipe | No; log flood only | Remove in minimal bundle patch after clean-boot regression check |
| `com.android.phone` (TeleService) | PERSISTENT telephony process; restart loop | Not for desktop apps; Bluetooth/telephony out of scope | Candidate removal with boot test; verify framework/telephony classes absent gracefully |
| `com.android.bluetooth` (Bluetooth APEX) | Bound `AdapterService`; restart loop | Bluetooth out of scope | Candidate removal/disable via bundle patch; verify no system_server fatal |
| Launcher3QuickStep | Bound `TouchInteractionService` + HOME | CLI launches via ActivityManager; no launcher UI required | Candidate removal after verifying no HOME fallback process replaces it |
| Calendar, CalendarProvider, Contacts, ContactsProvider, Dialer, Messaging, Camera2, Gallery2/Photopicker, DeskClock, QuickSearchBox, Browser2, Music | BOOT_COMPLETED / providers / user apps | Not for launching arbitrary installed APKs | Remove only after per-package boot/app-launch tests; preserve MediaProvider/DownloadProvider/ExternalStorageProvider |
| AdServices, OnDevicePersonalization, FederatedCompute, HealthConnect, DeviceDiagnostics, RkpdApp, Traceur, PrintSpooler, ManagedProvisioning, IMSEntitlement, CellBroadcast, DynamicSystem, StatementService | Module/app BOOT_COMPLETED receivers | No desktop feature depends on them; some are updatable APEX modules | Candidate disable/remove in Phase 5 with dependency and boot validation |
| NetworkStack, PermissionController, SystemUI, Settings/SettingsProvider, KeyChain, PackageInstaller, Shell, InputMethod (LatinIME), Media/Download/ExternalStorage providers, se, localtransport, keychain, artd, zygote, system_server | Genuine framework runtime dependencies / providers / input | Yes | Keep; only optimize startup ordering/sleeps |
| GMS/GSF/Vending (only when installed via `--gapps`) | GApps boot receivers/services | Required by GApps option; Play Store currently deferred | Keep when GApps overlay present; consider deferring noninteractive components in later phase |
| F-Droid | User-installed app; WorkManager `RescheduleReceiver` at boot | User app; should start on launch, not necessarily at boot | Keep package; stop via app lifecycle/force-stop when no window; do not delete user data |
| GPU server/allocator | Started by daemon; forked per client | Required for hardware acceleration, but not while idle | Make lifecycle demand-driven with Android session; later reduce per-client forks |
| `keystore2`, `surfaceflinger` sleeps | Blind shell sleeps | Genuine services needed, sleeps are not | Replace with readiness/dependency ordering in Phase 3 |

## Full running process inventory (settled clean boot before any test app launch)

Snapshot from `scripts/perf-baseline.py snapshot`; values are MiB from
`smaps_rollup`, sorted by PSS descending. `G/PID` is the guest PID from
`NSpid` when present.

| Host PID | G/PID | Group | RSS | PSS | USS | Swap | Command |
|---:|---:|---|---:|---:|---:|---:|---|
| 1609135 | 42 | android-core | 400.9 | 220.3 | 191.9 | 0.0 | `system_server` |
| 1610244 | 985 | zygote-child | 368.5 | 126.9 | 80.1 | 0.0 | `com.google.android.gms` |
| 1610052 | 805 | zygote-child | 332.9 | 102.3 | 56.6 | 0.0 | `com.google.android.gms.persistent` |
| 1609699 | 502 | zygote-child | 275.1 | 99.6 | 89.0 | 0.0 | `com.android.systemui` |
| 1610422 | 1159 | zygote-child | 310.6 | 82.5 | 52.2 | 0.0 | `com.android.vending` |
| 1609942 |  | gpu-child | 164.2 | 73.4 | 57.4 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1609894 |  | gpu-child | 162.0 | 71.7 | 56.1 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1609834 |  | gpu-child | 156.8 | 70.1 | 54.4 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1609890 | 676 | zygote-child | 252.7 | 64.7 | 51.8 | 0.0 | `com.android.launcher3` |
| 1610782 | 1506 | zygote-child | 270.4 | 50.4 | 19.8 | 0.0 | `com.google.android.gms.unstable` |
| 1609134 | 41 | input-bridge | 162.2 | 49.2 | 39.8 | 0.0 | `droidlinux-input` |
| 1609774 | 576 | zygote-child | 212.7 | 47.4 | 36.5 | 0.3 | `com.android.settings` |
| 1610723 | 1447 | zygote-child | 236.1 | 47.0 | 23.8 | 0.0 | `com.android.vending:background` |
| 1609494 |  | gpu-child | 122.2 | 42.4 | 32.4 | 25.6 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1610521 |  | gpu-child | 114.1 | 41.2 | 32.4 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1611279 | 1940 | zygote-child | 211.8 | 32.8 | 17.2 | 0.0 | `com.android.vending:quick_launch` |
| 1609128 | 35 | android-core | 42.9 | 29.3 | 26.9 | 0.0 | `/system/bin/surfaceflinger` |
| 1611037 | 1740 | zygote-child | 167.9 | 28.6 | 25.1 | 0.0 | `org.fdroid.fdroid` |
| 1611247 |  | gpu-child | 32.4 | 27.8 | 27.3 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1611430 | 2044 | zygote-child | 192.3 | 25.9 | 13.6 | 0.0 | `com.android.vending:instant_app_installer` |
| 1609839 | 637 | zygote-child | 162.9 | 23.9 | 20.3 | 0.1 | `com.android.permissioncontroller` |
| 1610431 | 1168 | zygote-child | 156.7 | 22.7 | 19.9 | 0.0 | `com.android.cellbroadcastreceiver.module` |
| 1610836 | 1560 | zygote-child | 166.6 | 22.0 | 15.7 | 0.0 | `com.android.providers.media.module` |
| 1609129 | 36 | android-core | 205.7 | 21.5 | 6.0 | 0.0 | `zygote64` |
| 1610007 | 761 | zygote-child | 171.8 | 19.3 | 14.2 | 0.0 | `com.android.inputmethod.latin` |
| 1609071 |  | gpu-allocator | 85.8 | 18.5 | 9.3 | 13.3 | `/usr/local/bin/droidlinux-gpu-allocator --socket /tmp/droidlinux-alloc.sock --render-node /dev/dri/renderD128` |
| 1612902 | 3125 | zygote-child | 162.7 | 18.1 | 13.0 | 0.0 | `com.android.phone` |
| 1610689 | 1413 | zygote-child | 144.1 | 15.2 | 12.4 | 0.0 | `com.android.adservices.api` |
| 1610949 | 1658 | zygote-child | 157.5 | 14.1 | 10.2 | 0.0 | `com.android.rkpdapp` |
| 1610186 | 937 | zygote-child | 157.4 | 13.9 | 9.9 | 0.0 | `android.process.acore` |
| 1609108 | 17 | android-core | 26.2 | 13.4 | 11.5 | 0.0 | `/system/bin/audioserver` |
| 1609727 | 529 | zygote-child | 151.7 | 12.9 | 9.4 | 0.0 | `com.android.networkstack.process` |
| 1610293 | 1030 | zygote-child | 141.2 | 12.0 | 9.3 | 0.0 | `com.android.contacts` |
| 1611021 | 1724 | zygote-child | 146.7 | 11.8 | 8.9 | 0.0 | `com.android.statementservice` |
| 1610864 |  | gpu-child | 16.5 | 11.7 | 11.1 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1610677 | 1401 | zygote-child | 145.7 | 11.6 | 8.7 | 0.0 | `com.android.messaging` |
| 1610560 | 1294 | zygote-child | 140.6 | 11.3 | 7.8 | 0.0 | `com.android.healthconnect.controller` |
| 1610589 | 1314 | zygote-child | 139.4 | 11.0 | 8.4 | 0.0 | `com.android.imsserviceentitlement` |
| 1610041 | 794 | zygote-child | 146.1 | 10.9 | 5.8 | 0.0 | `android.ext.services` |
| 1610200 | 951 | zygote-child | 150.7 | 10.2 | 6.8 | 0.0 | `android.process.media` |
| 1610469 | 1206 | zygote-child | 138.3 | 10.2 | 7.6 | 0.0 | `com.android.devicediagnostics` |
| 1610633 | 1357 | zygote-child | 138.1 | 9.9 | 7.3 | 0.0 | `com.android.managedprovisioning` |
| 1610402 | 1139 | zygote-child | 136.8 | 9.8 | 7.2 | 0.0 | `com.android.camera2` |
| 1610221 |  | gpu-child | 13.8 | 9.4 | 9.1 | 0.0 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |
| 1611088 | 1790 | zygote-child | 137.7 | 9.4 | 6.8 | 0.0 | `com.android.photopicker` |
| 1610759 | 1483 | zygote-child | 137.3 | 9.2 | 6.6 | 0.0 | `com.android.packageinstaller` |
| 1610367 | 1104 | zygote-child | 140.2 | 8.8 | 4.0 | 0.0 | `.adservices` |
| 1610129 | 880 | zygote-child | 138.0 | 8.4 | 5.7 | 0.0 | `com.android.printspooler` |
| 1610517 | 1254 | zygote-child | 134.0 | 8.0 | 5.5 | 0.0 | `com.android.federatedcompute.services` |
| 1610346 | 1083 | zygote-child | 136.4 | 7.9 | 5.2 | 0.0 | `com.android.traceur` |
| 1610383 | 1120 | zygote-child | 141.4 | 7.7 | 4.6 | 0.0 | `com.android.calendar` |
| 1609105 | 14 | android-core | 16.6 | 7.6 | 6.9 | 0.0 | `/system/bin/keystore2 /data/misc/keystore` |
| 1610519 | 1256 | zygote-child | 136.7 | 7.6 | 4.8 | 0.0 | `com.android.dynsystem:dynsystem` |
| 1609759 | 561 | zygote-child | 133.9 | 7.5 | 4.9 | 0.0 | `com.android.se` |
| 1610164 | 915 | zygote-child | 134.8 | 7.4 | 4.8 | 0.0 | `com.android.keychain` |
| 1610496 | 1233 | zygote-child | 134.0 | 7.4 | 4.8 | 0.0 | `com.android.dynsystem` |
| 1610133 | 884 | zygote-child | 133.6 | 7.3 | 4.7 | 0.0 | `com.android.emulator.multidisplay` |
| 1610718 | 1442 | zygote-child | 133.3 | 7.2 | 4.7 | 0.0 | `com.android.ondevicepersonalization.services` |
| 1610786 | 1510 | zygote-child | 141.4 | 7.0 | 4.1 | 0.0 | `com.android.providers.calendar` |
| 1609107 | 16 | android-core | 12.1 | 6.5 | 6.2 | 0.0 | `/vendor/bin/hw/android.hardware.audio.service` |
| 1610321 | 1058 | zygote-child | 136.4 | 6.3 | 3.5 | 0.0 | `com.android.quicksearchbox` |
| 1610477 | 1214 | zygote-child | 132.0 | 6.3 | 3.7 | 0.0 | `com.android.cellbroadcastreceiver` |
| 1609114 | 22 | android-core | 12.1 | 6.1 | 5.6 | 0.0 | `/system/bin/netd` |
| 1610976 | 1679 | zygote-child | 134.4 | 6.1 | 3.5 | 0.0 | `com.android.shell` |
| 1610982 | 1685 | zygote-child | 132.8 | 5.7 | 3.1 | 0.0 | `com.android.localtransport` |
| 1609065 |  | daemon | 6.2 | 4.1 | 4.0 | 0.2 | `target/debug/droidlinuxd --config /home/torchi/.config/droidlinux/config.toml` |
| 1609104 | 13 | android-core | 9.1 | 3.7 | 3.4 | 0.0 | `/vendor/bin/hw/android.hardware.security.keymint-service` |
| 1609122 | 30 | android-core | 9.8 | 3.2 | 2.9 | 0.0 | `/system/bin/vold --blkid_context=u:r:blkid:s0 --blkid_untrusted_context=u:r:blkid_untrusted:s0 --fsck_context=` |
| 1609093 | 2 | android-core | 7.3 | 3.1 | 3.0 | 0.0 | `/system/bin/logd` |
| 1609100 | 9 | android-core | 6.7 | 3.1 | 3.0 | 0.0 | `/system/bin/lmkd` |
| 1609124 | 32 | android-core | 5.6 | 2.7 | 2.7 | 0.0 | `/system/bin/tombstoned` |
| 1609133 | 40 | android-core | 11.6 | 2.4 | 2.0 | 0.0 | `/apex/com.android.art/bin/artd` |
| 1609097 | 6 | android-core | 7.8 | 2.2 | 1.9 | 0.0 | `/system/bin/installd` |
| 1609130 | 37 | android-core | 10.0 | 2.1 | 1.4 | 0.0 | `/system/bin/idmap2d` |
| 1609092 | 1 | sandbox | 4.2 | 2.0 | 1.3 | 0.1 | `/home/torchi/Projects/Android-Linux/target/debug/droidlinux-sandbox session --spec - --control-fd 7` |
| 1609098 | 7 | android-core | 6.1 | 2.0 | 1.9 | 0.0 | `/vendor/bin/hw/android.hardware.lights-service.example` |
| 1609094 | 3 | android-core | 6.4 | 1.7 | 1.4 | 0.0 | `/system/bin/servicemanager` |
| 1609095 | 4 | android-core | 7.4 | 1.7 | 1.3 | 0.0 | `/system/system_ext/bin/hwservicemanager` |
| 1609101 | 10 | android-core | 6.9 | 1.6 | 1.2 | 0.0 | `/vendor/bin/hw/android.hardware.health-service.example` |
| 1609123 | 31 | android-core | 7.0 | 1.6 | 1.3 | 0.0 | `/system/bin/storaged` |
| 1609099 | 8 | android-core | 6.3 | 1.4 | 1.2 | 0.0 | `/vendor/bin/hw/android.hardware.usb-service.example` |
| 1609106 | 15 | android-core | 6.4 | 1.4 | 1.2 | 0.0 | `/vendor/bin/hw/android.hardware.gnss-service.ranchu` |
| 1609102 | 11 | android-core | 7.0 | 1.3 | 1.0 | 0.0 | `/apex/com.android.hardware.gatekeeper/bin/hw/android.hardware.gatekeeper-service.nonsecure` |
| 1609103 | 12 | android-core | 7.2 | 1.3 | 1.0 | 0.0 | `/system/bin/gatekeeperd /data/misc` |
| 1609109 | 18 | android-core | 6.4 | 1.3 | 1.2 | 0.0 | `/vendor/bin/hw/android.hardware.sensors-service.example` |
| 1609127 | 34 | android-core | 6.1 | 1.3 | 1.1 | 0.0 | `/system/vendor/bin/hw/android.hardware.graphics.composer3-service.droidlinux` |
| 1609096 | 5 | android-core | 5.5 | 1.1 | 1.0 | 0.0 | `/system/bin/hw/android.system.suspend-service` |
| 1609125 | 33 | android-core | 6.0 | 1.0 | 0.9 | 0.0 | `/system/vendor/bin/hw/android.hardware.graphics.allocator-service.droidlinux` |
| 1609110 | 19 | android-core | 5.2 | 0.8 | 0.7 | 0.0 | `/apex/com.android.hardware.power/bin/hw/android.hardware.power-service.example` |
| 1609111 | 20 | android-core | 5.0 | 0.8 | 0.8 | 0.0 | `/apex/com.android.hardware.power/bin/hw/android.hardware.power.stats-service.example` |
| 1609088 |  | sandbox | 3.7 | 0.7 | 0.2 | 0.1 | `/home/torchi/Projects/Android-Linux/target/debug/droidlinux-sandbox session --spec - --control-fd 7` |
| 1609089 |  | sandbox | 2.2 | 0.6 | 0.1 | 0.1 | `/home/torchi/Projects/Android-Linux/target/debug/droidlinux-sandbox session --spec - --control-fd 7` |
| 1609066 |  | gpu-listener | 3.0 | 0.1 | 0.0 | 0.2 | `/usr/local/bin/droidlinux-gpu-server --socket /tmp/droidlinux-gpu.sock --render-node /dev/dri/renderD128` |

## Baseline artifacts and next steps

Raw JSON captures used for this report are in
`/tmp/opencode/baseline-cold-clean.json`,
`/tmp/opencode/baseline-settled-snap.json`, and
`/tmp/opencode/baseline-launch-fdroid.json` (scratch, not committed). They can
be regenerated with `scripts/perf-baseline.py`.

Phase 2 implementation will make the Android session demand-driven: keep
`droidlinuxd` (and its control socket) running with no Android/GPU processes,
start GPU daemons + session on the first `launch`/`install`/app query, and
gracefully stop the session + GPU daemons after the last presenter closes and
an idle timeout expires. Persistent `/data`, package state, and the daemon
itself remain, and explicit `shutdown` still performs a full clean teardown.


## Addendum: post-optimization snapshot and native input bridge (2026-12-28)

The baseline above is retained unchanged as the Phase 1 reference. Subsequent
committed work replaced the Java/ART input helper with the native Bionic C
`system/bin/droidlinux-input-bridge` built by `scripts/build-input-bridge.sh`.
It links only `libbinder_ndk.so`, `libdl.so`, and `libc.so`, serializes
genuine Android `KeyEvent`/`MotionEvent` Parcels directly, and uses
asynchronous `IInputManager.injectInputEventToTarget` mode 0 over Binder NDK.
No app_process/ART process is spawned for input, and the host input helper RSS
measured about 4.5 MB versus the old Java helper's 49.2 MB PSS in the baseline.

Latest development-payload measurements on the same host/bundle (scratch
captures, not committed):

- On-demand daemon idle: one `droidlinuxd` process at about 4.2 MB PSS;
  automatic idle stop leaves only the daemon; explicit shutdown leaves zero
  tracked processes in 0.1-0.8 s.
- Boot after host-network, netd, SystemUI-removal and permissions fixes:
  `session_state_running=0.497 s`, `sys.boot_completed=1` at 3.419 s,
  launch CLI complete at 4.630 s; F-Droid warm launch `TotalTime: 1034 ms`,
  `WaitTime: 1049 ms`, 60 processes, 1414.2 MB total PSS / 905.2 MB USS,
  empty crash buffer.
- First launch with the native input bridge: F-Droid COLD `TotalTime: 661 ms`,
  `WaitTime: 665 ms`; native input helper host RSS about 4.5 MB.
- Native input validation: host KWin Wayland mouse movement/click opened the
  F-Droid search screen through the real presenter -> native bridge ->
  `IInputManager` -> `InputDispatcher` path; the initial Parcel layout bug
  (an extra `eventTime` before pointer properties) was fixed and verified by
  successful injection. Keyboard/layout and touch parity validation remain
  tracked separately.
