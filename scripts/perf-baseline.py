#!/usr/bin/env python3
"""Measure droidlayer daemon/session startup, memory, and process inventory.

The tool is read-only for snapshot/status commands. The cold-start and
shutdown commands manage the configured droidlayerd process and are intended
for isolated benchmark runs.
"""
from __future__ import annotations

import argparse
import json
import os
import signal
import socket
import subprocess
import sys
import time
import tomllib
from dataclasses import dataclass
from pathlib import Path


@dataclass
class Proc:
    pid: int
    ppid: int
    comm: str
    cmdline: str
    rss_kb: int
    pss_kb: int
    uss_kb: int
    shared_kb: int
    swap_kb: int
    nspid: list[int]
    group: str = "other"

    @property
    def guest_pid(self) -> int | None:
        return self.nspid[-1] if len(self.nspid) > 1 else None


def read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def read_kb_field(text: str, name: str) -> int:
    for line in text.splitlines():
        if line.startswith(name + ":"):
            parts = line.split()
            if len(parts) >= 2 and parts[1].isdigit():
                return int(parts[1])
    return 0


def read_proc(pid: int) -> Proc | None:
    base = Path(f"/proc/{pid}")
    status = read_text(base / "status")
    if not status:
        return None
    comm = ""
    ppid = 0
    rss_kb = 0
    nspid: list[int] = []
    for line in status.splitlines():
        if line.startswith("Name:"):
            comm = line.split(":", 1)[1].strip()
        elif line.startswith("PPid:"):
            try:
                ppid = int(line.split(":", 1)[1].strip())
            except ValueError:
                ppid = 0
        elif line.startswith("VmRSS:"):
            rss_kb = int(line.split()[1])
        elif line.startswith("NSpid:"):
            nspid = [int(x) for x in line.split(":", 1)[1].split()]
    cmdline = read_text(base / "cmdline").replace("\0", " ").strip()
    smaps = read_text(base / "smaps_rollup")
    pss_kb = read_kb_field(smaps, "Pss")
    uss_kb = read_kb_field(smaps, "Private_Clean") + read_kb_field(smaps, "Private_Dirty")
    shared_kb = read_kb_field(smaps, "Shared_Clean") + read_kb_field(smaps, "Shared_Dirty")
    swap_kb = read_kb_field(smaps, "Swap")
    if not pss_kb:
        pss_kb = rss_kb
    return Proc(
        pid=pid,
        ppid=ppid,
        comm=comm,
        cmdline=cmdline,
        rss_kb=rss_kb,
        pss_kb=pss_kb,
        uss_kb=uss_kb,
        shared_kb=shared_kb,
        swap_kb=swap_kb,
        nspid=nspid,
    )


def all_procs() -> dict[int, Proc]:
    out: dict[int, Proc] = {}
    for entry in os.listdir("/proc"):
        if entry.isdigit():
            p = read_proc(int(entry))
            if p:
                out[p.pid] = p
    return out


def descendants(procs: dict[int, Proc], root: int) -> list[Proc]:
    children: dict[int, list[int]] = {}
    for p in procs.values():
        children.setdefault(p.ppid, []).append(p.pid)
    seen: set[int] = set()
    stack = [root]
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        stack.extend(children.get(pid, []))
    return [procs[pid] for pid in sorted(seen) if pid in procs]


def classify(procs: list[Proc], daemon_pid: int) -> None:
    by_pid = {p.pid: p for p in procs}
    zygote_pids = {p.pid for p in procs if len(p.nspid) > 1 and "zygote64" in p.cmdline}
    gpu_listener = next(
        (
            p.pid
            for p in procs
            if p.ppid == daemon_pid and "droidlayer-gpu-server" in p.cmdline
        ),
        None,
    )
    for p in procs:
        if p.pid == daemon_pid:
            p.group = "daemon"
        elif p.pid == gpu_listener or (
            gpu_listener is None and "droidlayer-gpu-server" in p.cmdline
        ):
            p.group = "gpu-listener"
        elif "droidlayer-gpu-server" in p.cmdline and p.ppid == gpu_listener:
            p.group = "gpu-child"
        elif "droidlayer-gpu-allocator" in p.cmdline:
            p.group = "gpu-allocator"
        elif "droidlayer-sandbox" in p.cmdline:
            p.group = "sandbox"
        elif "droidlayer-presenter" in p.cmdline:
            p.group = "presenter"
        elif "droidlayer-input" in p.cmdline or "droidlayer-input" in p.comm:
            p.group = "input-bridge"
        elif p.ppid in zygote_pids:
            p.group = "zygote-child"
        elif len(p.nspid) > 1:
            p.group = "android-core"
        else:
            p.group = "other"


def load_config(path: Path) -> dict:
    with path.open("rb") as f:
        return tomllib.load(f)


def resolve_paths(config_path: Path, cfg: dict) -> dict[str, Path]:
    paths = cfg.get("paths", {})
    data_home = Path(
        os.environ.get("XDG_DATA_HOME", str(Path.home() / ".local/share"))
    ) / "droidlayer"
    runtime = Path(
        os.environ.get("XDG_RUNTIME_DIR", f"/tmp/droidlayer-{os.getuid()}")
    ) / "droidlayer"
    def p(key: str, default: Path) -> Path:
        value = paths.get(key)
        if value is None:
            return default
        path = Path(value)
        return path if path.is_absolute() else config_path.parent / path
    return {
        "bundle": p("bundle", Path("/opt/droidlayer")),
        "data": p("data_dir", data_home / "data"),
        "logs": p("logs_dir", data_home / "logs"),
        "state": p("state_dir", data_home / "state"),
        "run": p("run_dir", runtime),
    }


def read_state(paths: dict[str, Path]) -> dict:
    try:
        return json.loads((paths["state"] / "state.json").read_text())
    except (OSError, json.JSONDecodeError):
        return {}


def daemon_pid_from_state(paths: dict[str, Path]) -> int | None:
    state = read_state(paths)
    pid = state.get("daemon_pid")
    if isinstance(pid, int) and Path(f"/proc/{pid}").exists():
        return pid
    try:
        pid = int((paths["run"] / "droidlayerd.pid").read_text().strip())
        if Path(f"/proc/{pid}").exists():
            return pid
    except (OSError, ValueError):
        pass
    return None


def summarize(procs: list[Proc]) -> dict[str, dict[str, float]]:
    groups: dict[str, dict[str, float]] = {}
    for p in procs:
        g = groups.setdefault(p.group, {"count": 0, "rss_kb": 0, "pss_kb": 0, "uss_kb": 0, "swap_kb": 0})
        g["count"] += 1
        g["rss_kb"] += p.rss_kb
        g["pss_kb"] += p.pss_kb
        g["uss_kb"] += p.uss_kb
        g["swap_kb"] += p.swap_kb
    return groups


def mb(kb: float) -> float:
    return round(kb / 1024.0, 1)


def snapshot_dict(paths: dict[str, Path], config_path: Path) -> dict:
    state = read_state(paths)
    pid = daemon_pid_from_state(paths)
    procs_all = all_procs()
    procs = descendants(procs_all, pid) if pid else []
    if pid:
        classify(procs, pid)
    groups = summarize(procs)
    return {
        "timestamp": time.time(),
        "host_pid": os.getpid(),
        "config": str(config_path),
        "daemon_pid": pid,
        "state": {
            k: state.get(k)
            for k in ("daemon_pid", "started_at_ms", "clean_shutdown", "session")
        },
        "summary": {
            g: {
                "count": int(v["count"]),
                "rss_mb": mb(v["rss_kb"]),
                "pss_mb": mb(v["pss_kb"]),
                "uss_mb": mb(v["uss_kb"]),
                "swap_mb": mb(v["swap_kb"]),
            }
            for g, v in sorted(groups.items())
        },
        "total": {
            "count": len(procs),
            "rss_mb": mb(sum(p.rss_kb for p in procs)),
            "pss_mb": mb(sum(p.pss_kb for p in procs)),
            "uss_mb": mb(sum(p.uss_kb for p in procs)),
            "swap_mb": mb(sum(p.swap_kb for p in procs)),
        },
        "processes": [
            {
                "pid": p.pid,
                "ppid": p.ppid,
                "guest_pid": p.guest_pid,
                "group": p.group,
                "comm": p.comm,
                "cmdline": p.cmdline,
                "rss_mb": mb(p.rss_kb),
                "pss_mb": mb(p.pss_kb),
                "uss_mb": mb(p.uss_kb),
                "swap_mb": mb(p.swap_kb),
            }
            for p in procs
        ],
    }


def print_snapshot(snap: dict) -> None:
    print(f"daemon_pid={snap['daemon_pid']} processes={snap['total']['count']}")
    print(
        "TOTAL "
        f"rss={snap['total']['rss_mb']}MB pss={snap['total']['pss_mb']}MB "
        f"uss={snap['total']['uss_mb']}MB swap={snap['total']['swap_mb']}MB"
    )
    print()
    print(f"{'group':<16} {'count':>5} {'RSS MB':>9} {'PSS MB':>9} {'USS MB':>9} {'Swap MB':>9}")
    for group, row in snap["summary"].items():
        print(
            f"{group:<16} {row['count']:>5} {row['rss_mb']:>9.1f} "
            f"{row['pss_mb']:>9.1f} {row['uss_mb']:>9.1f} {row['swap_mb']:>9.1f}"
        )
    print()
    print(f"{'PID':>8} {'G/PID':>8} {'RSS':>7} {'PSS':>7} {'USS':>7} {'GROUP':<14} COMMAND")
    for p in sorted(snap["processes"], key=lambda x: (-x["pss_mb"], x["pid"])):
        gp = p["guest_pid"] if p["guest_pid"] is not None else ""
        cmd = p["cmdline"] or p["comm"]
        print(
            f"{p['pid']:>8} {str(gp):>8} {p['rss_mb']:>7.1f} {p['pss_mb']:>7.1f} "
            f"{p['uss_mb']:>7.1f} {p['group']:<14} {cmd[:120]}"
        )


def wait_for_exit(pid: int, timeout: float) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not Path(f"/proc/{pid}").exists():
            return True
        time.sleep(0.05)
    return False


def daemon_processes(pid: int) -> list[Proc]:
    procs = all_procs()
    if pid not in procs:
        return []
    return descendants(procs, pid)


def control_socket_ready(paths: dict[str, Path]) -> bool:
    sock_path = paths["run"] / "droidlayerd.sock"
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(0.2)
            s.connect(str(sock_path))
        return True
    except OSError:
        return False


def guest_boot_completed(procs: list[Proc]) -> bool:
    zygote = next(
        (p for p in procs if len(p.nspid) > 1 and "zygote64" in p.cmdline),
        None,
    )
    if not zygote:
        return False
    try:
        res = subprocess.run(
            [
                "nsenter",
                "-U",
                "-m",
                "-t",
                str(zygote.pid),
                "/system/bin/getprop",
                "sys.boot_completed",
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=2,
        )
        return res.returncode == 0 and res.stdout.strip() == "1"
    except (OSError, subprocess.TimeoutExpired):
        return False


def shutdown_daemon(
    config: Path, cli: Path, timeout: float = 20.0
) -> tuple[int | None, float, int]:
    """Stop the daemon and return (pid, elapsed_s, remaining_process_count)."""
    paths = resolve_paths(config, load_config(config))
    pid = daemon_pid_from_state(paths)
    if pid is None:
        return None, 0.0, 0
    t0 = time.monotonic()
    subprocess.run(
        [str(cli), "--config", str(config), "shutdown"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=timeout,
    )
    wait_for_exit(pid, timeout)
    # Wait until the process tree is gone, otherwise cleanup is incomplete.
    deadline = time.monotonic() + timeout
    remaining = -1
    while time.monotonic() < deadline:
        if not Path(f"/proc/{pid}").exists():
            remaining = sum(
                1
                for p in all_procs().values()
                if p.pid != os.getpid()
                and (
                    p.comm.startswith("droidlayer")
                    or (p.nspid and len(p.nspid) > 1)
                )
            )
            if remaining == 0:
                break
        time.sleep(0.05)
    return pid, time.monotonic() - t0, max(remaining, 0)


def cmd_snapshot(args: argparse.Namespace) -> int:
    config = Path(args.config).expanduser()
    paths = resolve_paths(config, load_config(config))
    snap = snapshot_dict(paths, config)
    if args.json:
        Path(args.json).write_text(json.dumps(snap, indent=2) + "\n")
    print_snapshot(snap)
    return 0


def cmd_shutdown(args: argparse.Namespace) -> int:
    config = Path(args.config).expanduser()
    pid, elapsed, remaining = shutdown_daemon(
        config, Path(args.cli).expanduser(), args.timeout
    )
    print(
        f"stopped daemon pid={pid} in {elapsed:.3f}s"
        if pid
        else "daemon not running"
    )
    print(f"remaining tracked processes={remaining}")
    return 0 if remaining == 0 else 1


def find_presenter_pids(package: str | None = None) -> list[int]:
    pids: list[int] = []
    for p in all_procs().values():
        if "droidlayer-presenter" not in p.cmdline:
            continue
        if package is not None and f"droidlayer-{package}" not in p.cmdline:
            continue
        pids.append(p.pid)
    return sorted(pids)


def cmd_cold_start(args: argparse.Namespace) -> int:
    config = Path(args.config).expanduser()
    cfg = load_config(config)
    paths = resolve_paths(config, cfg)
    existing = daemon_pid_from_state(paths)
    if existing:
        print(f"daemon already running pid={existing}; stop it first", file=sys.stderr)
        return 2
    daemon = Path(args.daemon).expanduser()
    if not daemon.exists():
        print(f"daemon binary not found: {daemon}", file=sys.stderr)
        return 2
    cli = Path(args.cli).expanduser()
    log_path = Path(args.log).expanduser() if args.log else None
    if log_path:
        log_path.parent.mkdir(parents=True, exist_ok=True)
        log_f = log_path.open("wb")
    else:
        log_f = open(os.devnull, "wb")
    t0 = time.monotonic()
    proc = subprocess.Popen(
        [str(daemon), "--config", str(config)],
        stdout=log_f,
        stderr=log_f,
        stdin=subprocess.DEVNULL,
        start_new_session=True,
    )
    milestones: dict[str, float | None] = {
        "spawn": 0.0,
        "state_visible": None,
        "socket_ready": None,
        "session_state_running": None,
        "boot_completed": None,
        "presenter_ready": None,
        "launch_cli_complete": None,
    }
    launch_proc: subprocess.Popen[str] | None = None
    launch_output = ""
    launch_rc: int | None = None
    last_boot_probe = -1.0
    deadline = time.monotonic() + args.timeout
    try:
        while time.monotonic() < deadline:
            now = time.monotonic() - t0
            if proc.poll() is not None:
                print(f"daemon exited early code={proc.returncode}", file=sys.stderr)
                return 1
            state = read_state(paths)
            if state.get("daemon_pid") == proc.pid and milestones["state_visible"] is None:
                milestones["state_visible"] = now
            if milestones["socket_ready"] is None and control_socket_ready(paths):
                milestones["socket_ready"] = now
            if args.launch:
                if milestones["socket_ready"] is not None and launch_proc is None:
                    launch_proc = subprocess.Popen(
                        [str(cli), "--config", str(config), "launch", args.launch],
                        stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT,
                        text=True,
                    )
                if launch_proc is not None:
                    if (
                        milestones["session_state_running"] is None
                        and state.get("session", {}).get("state") == "running"
                    ):
                        milestones["session_state_running"] = now
                    if (
                        milestones["presenter_ready"] is None
                        and find_presenter_pids(args.launch)
                    ):
                        milestones["presenter_ready"] = now
                    if (
                        milestones["session_state_running"] is not None
                        and milestones["boot_completed"] is None
                        and now - last_boot_probe >= 0.2
                    ):
                        last_boot_probe = now
                        if guest_boot_completed(daemon_processes(proc.pid)):
                            milestones["boot_completed"] = now
                    if launch_proc.poll() is not None:
                        launch_output = launch_proc.stdout.read() if launch_proc.stdout else ""
                        launch_rc = launch_proc.returncode
                        milestones["launch_cli_complete"] = now
                        if milestones["presenter_ready"] is not None or launch_rc != 0:
                            break
                else:
                    time.sleep(0.02)
                    continue
            else:
                if (
                    milestones["socket_ready"] is not None
                    and milestones["session_state_running"] is None
                    and state.get("session", {}).get("state") == "running"
                ):
                    milestones["session_state_running"] = now
                if (
                    milestones["session_state_running"] is not None
                    and milestones["boot_completed"] is None
                ):
                    if guest_boot_completed(daemon_processes(proc.pid)):
                        milestones["boot_completed"] = now
                        break
            time.sleep(0.05)
        if launch_proc is not None and launch_proc.poll() is None:
            launch_proc.kill()
            launch_proc.wait()
        if args.launch:
            if launch_rc != 0 or milestones["presenter_ready"] is None:
                print(
                    "timed out waiting for presenter after launch "
                    f"(rc={launch_rc}, presenter={milestones['presenter_ready']})",
                    file=sys.stderr,
                )
                return 1
        elif milestones["boot_completed"] is None:
            print("timed out waiting for sys.boot_completed", file=sys.stderr)
            return 1
        # Allow the first-frame/system settling interval, then snapshot.
        time.sleep(args.settle)
        snap = snapshot_dict(paths, config)
        report = {
            "config": str(config),
            "daemon_pid": proc.pid,
            "launch_package": args.launch,
            "launch_returncode": launch_rc,
            "launch_output": launch_output,
            "milestones_s": milestones,
            "settle_s": args.settle,
            "snapshot": snap,
        }
        if args.json:
            Path(args.json).write_text(json.dumps(report, indent=2) + "\n")
        print(f"spawn={milestones['spawn']:.3f}s")
        keys = [
            "state_visible",
            "socket_ready",
            "session_state_running",
            "boot_completed",
        ]
        if args.launch:
            keys.extend(["presenter_ready", "launch_cli_complete"])
        for key in keys:
            val = milestones[key]
            print(f"{key}={val:.3f}s" if val is not None else f"{key}=timeout")
        if launch_output:
            print(launch_output.strip())
        print_snapshot(snap)
        return 0 if not args.launch or launch_rc == 0 else 1
    finally:
        if launch_proc is not None and launch_proc.poll() is None:
            launch_proc.kill()
            launch_proc.wait()
        log_f.close()


def cmd_launch(args: argparse.Namespace) -> int:
    config = Path(args.config).expanduser()
    cfg = load_config(config)
    paths = resolve_paths(config, cfg)
    cli = Path(args.cli).expanduser()
    before = snapshot_dict(paths, config)
    t0 = time.monotonic()
    res = subprocess.run(
        [str(cli), "--config", str(config), "launch", args.package],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        timeout=args.timeout,
    )
    cli_elapsed = time.monotonic() - t0
    presenter_at = None
    deadline = time.monotonic() + args.presenter_timeout
    while time.monotonic() < deadline:
        if find_presenter_pids(args.package):
            presenter_at = time.monotonic() - t0
            break
        time.sleep(0.02)
    time.sleep(args.settle)
    after = snapshot_dict(paths, config)
    report = {
        "package": args.package,
        "returncode": res.returncode,
        "cli_elapsed_s": round(cli_elapsed, 3),
        "presenter_elapsed_s": round(presenter_at, 3) if presenter_at is not None else None,
        "output": res.stdout,
        "snapshot_before": before,
        "snapshot_after": after,
    }
    if args.json:
        Path(args.json).write_text(json.dumps(report, indent=2) + "\n")
    presenter_text = f"{presenter_at:.3f}s" if presenter_at is not None else "timeout"
    print(
        f"package={args.package} rc={res.returncode} cli={cli_elapsed:.3f}s "
        f"presenter={presenter_text}"
    )
    print(res.stdout.strip())
    print(f"processes before={before['total']['count']} after={after['total']['count']}")
    return 0 if res.returncode == 0 else res.returncode


def cmd_idle_stop(args: argparse.Namespace) -> int:
    config = Path(args.config).expanduser()
    cfg = load_config(config)
    paths = resolve_paths(config, cfg)
    pid = daemon_pid_from_state(paths)
    if pid is None:
        print("daemon not running", file=sys.stderr)
        return 2
    procs = descendants(all_procs(), pid)
    presenter_pids = [
        p.pid for p in procs if "droidlayer-presenter" in p.cmdline
    ]
    if not presenter_pids:
        print("no presenter window is open", file=sys.stderr)
        return 2
    t0 = time.monotonic()
    for presenter_pid in presenter_pids:
        os.kill(presenter_pid, signal.SIGTERM)
    deadline = time.monotonic() + args.timeout
    elapsed: float | None = None
    while time.monotonic() < deadline:
        state = read_state(paths)
        current = descendants(all_procs(), pid)
        if state.get("session", {}).get("state") == "idle" and len(current) == 1:
            elapsed = time.monotonic() - t0
            break
        time.sleep(0.05)
    snap = snapshot_dict(paths, config)
    report = {
        "config": str(config),
        "daemon_pid": pid,
        "presenter_pids": presenter_pids,
        "idle_stop_elapsed_s": round(elapsed, 3) if elapsed is not None else None,
        "snapshot": snap,
    }
    if args.json:
        Path(args.json).write_text(json.dumps(report, indent=2) + "\n")
    if elapsed is None:
        print("timed out waiting for daemon idle state", file=sys.stderr)
        print_snapshot(snap)
        return 1
    print(
        f"idle stop complete in {elapsed:.3f}s; remaining processes="
        f"{snap['total']['count']} pss={snap['total']['pss_mb']}MB"
    )
    print_snapshot(snap)
    return 0 if snap["total"]["count"] == 1 else 1


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__)
    p.set_defaults(config=str(Path.home() / ".config/droidlayer/config.toml"))
    sub = p.add_subparsers(dest="command", required=True)

    ps = sub.add_parser("snapshot", help="capture live process and memory snapshot")
    ps.add_argument("--config", default=argparse.SUPPRESS)
    ps.add_argument("--json")
    ps.set_defaults(func=cmd_snapshot)

    pd = sub.add_parser("shutdown", help="gracefully stop droidlayerd and verify cleanup")
    pd.add_argument("--config", default=argparse.SUPPRESS)
    pd.add_argument("--cli", default="target/debug/droidlayer")
    pd.add_argument("--timeout", type=float, default=20.0)
    pd.set_defaults(func=cmd_shutdown)

    pc = sub.add_parser(
        "cold-start", help="start droidlayerd and time session/launch milestones"
    )
    pc.add_argument("--config", default=argparse.SUPPRESS)
    pc.add_argument("--daemon", default="target/debug/droidlayerd")
    pc.add_argument("--cli", default="target/debug/droidlayer")
    pc.add_argument(
        "--launch",
        metavar="PACKAGE",
        help="trigger an on-demand session by launching this package",
    )
    pc.add_argument("--log")
    pc.add_argument("--json")
    pc.add_argument("--timeout", type=float, default=120.0)
    pc.add_argument("--settle", type=float, default=3.0)
    pc.set_defaults(func=cmd_cold_start)

    pl = sub.add_parser("launch", help="time an app launch and presenter appearance")
    pl.add_argument("--config", default=argparse.SUPPRESS)
    pl.add_argument("--cli", default="target/debug/droidlayer")
    pl.add_argument("package")
    pl.add_argument("--json")
    pl.add_argument("--timeout", type=float, default=60.0)
    pl.add_argument("--presenter-timeout", type=float, default=30.0)
    pl.add_argument("--settle", type=float, default=1.0)
    pl.set_defaults(func=cmd_launch)

    pi = sub.add_parser(
        "idle-stop", help="close the presenter and time automatic Android shutdown"
    )
    pi.add_argument("--config", default=argparse.SUPPRESS)
    pi.add_argument("--json")
    pi.add_argument("--timeout", type=float, default=30.0)
    pi.set_defaults(func=cmd_idle_stop)
    return p


def main() -> int:
    args = build_parser().parse_args()
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
