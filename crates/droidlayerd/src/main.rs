mod clipboard;
mod portal;

use droidlayer_runtime::bundle::Bundle;
use droidlayer_runtime::config::{self, Profile, ResolvedConfig, RestartPolicy, TaskConfig};
use droidlayer_runtime::control::{
    ControlRequest, ControlResponse, DaemonStatus, ExitReport, OperationResult, SessionStatus,
    StatusReport, TaskStatusReport,
};
use droidlayer_runtime::desktop;
use droidlayer_runtime::idmap;
use droidlayer_runtime::layout::{InstanceLock, RuntimeLayout};
use droidlayer_runtime::network::{self, HostNetworkPublisher};
use droidlayer_runtime::package::stage_package;
use droidlayer_sandbox::{
    SandboxSpec, SessionCommand, SessionEvent, StdioMode, TaskProfile, TaskSpec,
};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

fn install_signal_handlers() {
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_signal as *const () as usize;
        sa.sa_flags = 0;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

struct Logger {
    file: File,
}

impl Logger {
    fn open(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o640)
            .open(path)
            .map_err(|e| format!("open log {}: {e}", path.display()))?;
        Ok(Self { file })
    }
    fn log(&mut self, level: &str, msg: &str) {
        let ms = now_ms();
        let line = format!("[droidlayerd {}] {} {}\n", ms, level, msg);
        let _ = self.file.write_all(line.as_bytes());
        let _ = self.file.flush();
        eprint!("{}", line);
    }
}

struct TaskRuntime {
    cfg: TaskConfig,
    state: String,
    pid: Option<i32>,
    last_exit: Option<ExitReport>,
    restarts: u32,
    restart_at: Option<Instant>,
    failure_streak: u32,
}

impl TaskRuntime {
    fn new(cfg: TaskConfig) -> Self {
        Self {
            cfg,
            state: "pending".into(),
            pid: None,
            last_exit: None,
            restarts: 0,
            restart_at: None,
            failure_streak: 0,
        }
    }
}

struct SessionHandle {
    child: Child,
    stream: UnixStream,
    read_buf: Vec<u8>,
    ready: bool,
    pid: u32,
    landlock_abi: Option<i64>,
}

#[derive(Debug, Clone)]
struct OpCompletion {
    code: Option<i32>,
    signal: Option<i32>,
}

struct PendingOp {
    action: String,
    spawned: bool,
    completion: Option<OpCompletion>,
    error: Option<String>,
}

struct PresenterHandle {
    child: Child,
    package: String,
}

struct ControllerConnection {
    stream: UnixStream,
    read_buf: Vec<u8>,
    next_req: u64,
}

struct ControllerLaunchResult {
    ok: bool,
    display_id: i64,
    task_id: i64,
    message: String,
}

struct Daemon {
    cfg: ResolvedConfig,
    layout: RuntimeLayout,
    sandbox_bin: PathBuf,
    logger: Logger,
    _lock: InstanceLock,
    listener: UnixListener,
    started_at_ms: u128,
    session: Option<SessionHandle>,
    session_state: String,
    session_desired: bool,
    idle_deadline: Option<Instant>,
    stopping_for_idle: bool,
    idle_stop_deadline: Option<Instant>,
    last_landlock_abi: Option<i64>,
    session_restarts: u32,
    session_restart_at: Option<Instant>,
    session_backoff_ms: u64,
    session_error: Option<String>,
    tasks: Vec<TaskRuntime>,
    pending_ops: HashMap<String, PendingOp>,
    presenters: HashMap<i64, PresenterHandle>,
    controller: Option<ControllerConnection>,
    controller_retry_at: Option<Instant>,
    launch_results: HashMap<String, ControllerLaunchResult>,
    pending_guest_apps: Vec<desktop::GuestAppInfo>,
    gpu_daemon: Option<Child>,
    allocator_daemon: Option<Child>,
    audio_bridge: Option<Child>,
    gpu_retry_at: Option<Instant>,
    allocator_retry_at: Option<Instant>,
    audio_retry_at: Option<Instant>,
    next_op_seq: u64,
    shutting_down: bool,
    shutdown_deadline: Option<Instant>,
    clean_shutdown: bool,
    network_publisher: HostNetworkPublisher,
    network_retry_at: Option<Instant>,
    spec: SandboxSpec,
}

fn find_presenter_bin() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("DROIDLAYER_PRESENTER_BIN") {
        let p = PathBuf::from(p);
        let md = fs::metadata(&p)
            .map_err(|e| format!("DROIDLAYER_PRESENTER_BIN {}: {e}", p.display()))?;
        if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
            return Err(format!(
                "DROIDLAYER_PRESENTER_BIN {} is not executable",
                p.display()
            ));
        }
        return Ok(p);
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let candidate = dir.join("droidlayer-presenter");
    let md = fs::metadata(&candidate).map_err(|e| {
        format!(
            "cannot find Wayland presenter {} ({e}); build the workspace or set DROIDLAYER_PRESENTER_BIN",
            candidate.display()
        )
    })?;
    if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
        return Err(format!("{} is not executable", candidate.display()));
    }
    Ok(candidate)
}

fn find_sandbox_bin() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("DROIDLAYER_SANDBOX_BIN") {
        let p = PathBuf::from(p);
        let md =
            fs::metadata(&p).map_err(|e| format!("DROIDLAYER_SANDBOX_BIN {}: {e}", p.display()))?;
        if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
            return Err(format!(
                "DROIDLAYER_SANDBOX_BIN {} is not executable",
                p.display()
            ));
        }
        return Ok(p);
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let candidate = dir.join("droidlayer-sandbox");
    let md = fs::metadata(&candidate).map_err(|e| {
        format!(
            "cannot find sandbox helper {} ({e}); build the workspace or set DROIDLAYER_SANDBOX_BIN",
            candidate.display()
        )
    })?;
    if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
        return Err(format!("{} is not executable", candidate.display()));
    }
    Ok(candidate)
}

fn check_executable(path: &Path, what: &str) -> Result<PathBuf, String> {
    let md = fs::metadata(path).map_err(|e| format!("{what} {}: {e}", path.display()))?;
    if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
        return Err(format!("{what} {} is not executable", path.display()));
    }
    Ok(path.to_path_buf())
}

fn find_gpu_daemon(cfg: &ResolvedConfig) -> Result<PathBuf, String> {
    if let Some(p) = cfg.graphics.gpu_daemon.as_ref() {
        return check_executable(p, "graphics.gpu_daemon");
    }
    if let Some(p) = std::env::var_os("DROIDLAYER_GPU_DAEMON") {
        return check_executable(Path::new(&p), "DROIDLAYER_GPU_DAEMON");
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    for candidate in [dir.join("droidlayer-gpu-server")] {
        if let Ok(found) = check_executable(&candidate, "GPU daemon") {
            return Ok(found);
        }
    }
    Err(format!(
        "cannot find droidlayer-gpu-server in {}; install it or set graphics.gpu_daemon",
        dir.display()
    ))
}

fn find_allocator_daemon(cfg: &ResolvedConfig) -> Result<PathBuf, String> {
    if let Some(p) = cfg.graphics.allocator_daemon.as_ref() {
        return check_executable(p, "graphics.allocator_daemon");
    }
    if let Some(p) = std::env::var_os("DROIDLAYER_GPU_ALLOCATOR") {
        return check_executable(Path::new(&p), "DROIDLAYER_GPU_ALLOCATOR");
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let candidate = dir.join("droidlayer-gpu-allocator");
    check_executable(&candidate, "GPU allocator daemon").map_err(|_| {
        format!(
            "cannot find droidlayer-gpu-allocator in {}; install it or set graphics.allocator_daemon",
            dir.display()
        )
    })
}

fn find_audio_bridge(cfg: &ResolvedConfig) -> Result<PathBuf, String> {
    if let Some(p) = cfg.audio.bridge_daemon.as_ref() {
        return check_executable(p, "audio.bridge_daemon");
    }
    if let Some(p) = std::env::var_os("DROIDLAYER_AUDIO_BRIDGE") {
        return check_executable(Path::new(&p), "DROIDLAYER_AUDIO_BRIDGE");
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let candidate = dir.join("droidlayer-audio-bridge");
    check_executable(&candidate, "audio bridge").map_err(|_| {
        format!(
            "cannot find droidlayer-audio-bridge in {}; install it or set audio.bridge_daemon",
            dir.display()
        )
    })
}

fn recv_available(fd: RawFd, buf: &mut Vec<u8>) -> Result<bool, String> {
    let mut chunk = [0u8; 4096];
    loop {
        let n = unsafe {
            libc::recv(
                fd,
                chunk.as_mut_ptr() as *mut libc::c_void,
                chunk.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if n > 0 {
            buf.extend_from_slice(&chunk[..n as usize]);
        } else if n == 0 {
            return Ok(false);
        } else {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if e.raw_os_error() == Some(libc::EAGAIN) || e.raw_os_error() == Some(libc::EWOULDBLOCK)
            {
                return Ok(true);
            }
            return Err(format!("recv session event: {e}"));
        }
    }
}

fn send_session_command(stream: &mut UnixStream, cmd: &SessionCommand) -> Result<(), String> {
    let mut line = serde_json::to_vec(cmd).map_err(|e| format!("encode session command: {e}"))?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .map_err(|e| format!("write session command: {e}"))
}

impl Daemon {
    fn log(&mut self, level: &str, msg: &str) {
        self.logger.log(level, msg);
    }

    fn status_report(&self) -> StatusReport {
        StatusReport {
            daemon: DaemonStatus {
                pid: std::process::id(),
                started_at_ms: self.started_at_ms,
                config_path: self.cfg.config_path.display().to_string(),
                bundle_dir: self.cfg.bundle_dir.display().to_string(),
                data_dir: self.layout.data_dir.display().to_string(),
                logs_dir: self.layout.logs_dir.display().to_string(),
                run_dir: self.layout.run_dir.display().to_string(),
                clean_shutdown: self.clean_shutdown,
            },
            session: SessionStatus {
                state: self.session_state.clone(),
                pid: self.session.as_ref().map(|s| s.pid),
                restarts: self.session_restarts,
                binderfs: self.cfg.session.binderfs,
                landlock_abi: self
                    .session
                    .as_ref()
                    .and_then(|s| s.landlock_abi)
                    .or(self.last_landlock_abi),
            },
            tasks: self
                .tasks
                .iter()
                .map(|t| TaskStatusReport {
                    id: t.cfg.id.clone(),
                    profile: match t.cfg.profile {
                        Profile::App => "app".into(),
                        Profile::System => "system".into(),
                    },
                    uid: t.cfg.uid,
                    gid: t.cfg.gid,
                    state: t.state.clone(),
                    pid: t.pid,
                    last_exit: t.last_exit.clone(),
                    restarts: t.restarts,
                })
                .collect(),
        }
    }

    fn write_state(&mut self) {
        let status = self.status_report();
        let value = serde_json::json!({
            "daemon_pid": status.daemon.pid,
            "started_at_ms": status.daemon.started_at_ms,
            "clean_shutdown": status.daemon.clean_shutdown,
            "session": status.session,
            "tasks": status.tasks,
        });
        if let Err(e) = self.layout.write_state(&value) {
            self.log("WARN", &format!("write state: {e}"));
        }
    }

    fn create_session_handle(&mut self) -> Result<SessionHandle, String> {
        let spec_json =
            serde_json::to_vec(&self.spec).map_err(|e| format!("serialize sandbox spec: {e}"))?;
        let (host_end, child_end) =
            UnixStream::pair().map_err(|e| format!("create session control socketpair: {e}"))?;
        let child_fd = child_end.as_raw_fd();
        let log_path = self.layout.session_log();
        let log1 = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o640)
            .open(&log_path)
            .map_err(|e| format!("open {}: {e}", log_path.display()))?;
        let log2 = log1
            .try_clone()
            .map_err(|e| format!("clone session log fd: {e}"))?;
        {
            let mut f = log1.try_clone().map_err(|e| format!("clone log: {e}"))?;
            let marker = format!(
                "[droidlayerd {}] starting Android session via {}\n",
                now_ms(),
                self.sandbox_bin.display()
            );
            let _ = f.write_all(marker.as_bytes());
        }
        let mut cmd = Command::new(&self.sandbox_bin);
        cmd.arg("session")
            .arg("--spec")
            .arg("-")
            .arg("--control-fd")
            .arg(child_fd.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::from(log1))
            .stderr(Stdio::from(log2))
            .process_group(0);
        unsafe {
            cmd.pre_exec(move || {
                let flags = libc::fcntl(child_fd, libc::F_GETFD);
                if flags < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::fcntl(child_fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
                Ok(())
            });
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("spawn sandbox helper {}: {e}", self.sandbox_bin.display()))?;
        drop(child_end);
        let pid = child.id();
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&spec_json)
                .map_err(|e| format!("write sandbox spec: {e}"))?;
        }
        Ok(SessionHandle {
            child,
            stream: host_end,
            read_buf: Vec::new(),
            ready: false,
            pid,
            landlock_abi: None,
        })
    }

    fn start_session(&mut self) {
        self.prepare_wm_dir();
        match self.create_session_handle() {
            Ok(h) => {
                self.log(
                    "INFO",
                    &format!(
                        "started session helper pid={} (binderfs={})",
                        h.pid, self.spec.binderfs
                    ),
                );
                self.session = Some(h);
                self.session_state = "starting".into();
                self.session_error = None;
                self.session_restart_at = None;
                self.write_state();
            }
            Err(e) => {
                self.log("ERROR", &format!("failed to start session: {e}"));
                self.session_state = "restarting".into();
                self.session_error = Some(e);
                self.schedule_session_restart();
            }
        }
    }

    fn schedule_session_restart(&mut self) {
        if self.shutting_down {
            return;
        }
        let delay = Duration::from_millis(self.session_backoff_ms);
        self.session_restart_at = Some(Instant::now() + delay);
        self.session_backoff_ms = (self.session_backoff_ms * 2).min(5000);
        self.session_restarts += 1;
        self.log(
            "WARN",
            &format!("session will restart in {} ms", delay.as_millis()),
        );
        self.write_state();
    }

    fn send_spawn(&mut self, idx: usize) {
        let t = &self.tasks[idx];
        let task = TaskSpec {
            id: t.cfg.id.clone(),
            program: t.cfg.program.clone(),
            args: t.cfg.args.clone(),
            env: t.cfg.env.clone(),
            profile: match t.cfg.profile {
                Profile::App => TaskProfile::App,
                Profile::System => TaskProfile::System,
            },
            uid: t.cfg.uid,
            gid: t.cfg.gid,
            property_permissions: t.cfg.property_permissions.clone(),
            child_property_permissions: t.cfg.child_property_permissions.clone(),
            capabilities: t.cfg.capabilities.clone(),
            interfaces: t.cfg.interfaces.clone(),
            sockets: t.cfg.sockets.clone(),
            stdio: t.cfg.stdio,
        };
        let cmd = SessionCommand::Spawn { task };
        let id = self.tasks[idx].cfg.id.clone();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.ready {
            return;
        }
        match send_session_command(&mut session.stream, &cmd) {
            Ok(()) => {
                self.tasks[idx].state = "starting".into();
                self.tasks[idx].restart_at = None;
                self.log("INFO", &format!("requested spawn of task {id}"));
            }
            Err(e) => {
                self.log("ERROR", &format!("spawn {id} failed to send: {e}"));
            }
        }
    }

    fn spawn_pending_tasks(&mut self) {
        if self.shutting_down {
            return;
        }
        let ready = self.session.as_ref().map(|s| s.ready).unwrap_or(false);
        if !ready {
            return;
        }
        for i in 0..self.tasks.len() {
            if self.tasks[i].state == "pending" {
                self.send_spawn(i);
            }
        }
    }

    fn spawn_display_setup(&mut self) {
        if self.shutting_down {
            return;
        }
        let id = self.allocate_op_id("display-setup");
        let script = r#"exec >/dev/null 2>&1
i=0
while [ "$(/system/bin/getprop sys.boot_completed 2>/dev/null)" != "1" ]; do
  i=$((i + 1))
  if [ "$i" -ge 2400 ]; then exit 1; fi
  sleep 0.05
done
# Let the first activity launch finish before running two JVM-based settings
# commands so they do not compete with app startup on the cold path.
sleep 1
/system/bin/cmd settings put system screen_off_timeout 2147483647
/system/bin/cmd settings put global stay_on_while_plugged_in 7
# Repair the device name persisted by an older emulator-identity first boot.
current_name=$(/system/bin/cmd settings get global device_name 2>/dev/null || true)
case "$current_name" in
  *"Android SDK built"*|*emulator*|*Emulator*|sdk_gphone*)
    /system/bin/cmd settings put global device_name "Googlebook Acer 14"
    ;;
esac
exit 0
"#;
        if let Err(e) = self.spawn_op_task(&id, "display-setup", script, Vec::new()) {
            self.log(
                "WARN",
                &format!("failed to request display setup operation: {e}"),
            );
        }
    }

    fn handle_session_event(&mut self, ev: SessionEvent) {
        match ev {
            SessionEvent::Ready {
                landlock_abi,
                uid_map: _,
                gid_map: _,
            } => {
                if let Some(s) = self.session.as_mut() {
                    s.ready = true;
                    s.landlock_abi = Some(landlock_abi);
                }
                self.last_landlock_abi = Some(landlock_abi);
                self.session_state = "running".into();
                self.session_backoff_ms = 500;
                self.log(
                    "INFO",
                    &format!("session ready (Landlock ABI {landlock_abi})"),
                );
                self.write_state();
                if self.shutting_down {
                    let grace = self.cfg.daemon.shutdown_grace_ms;
                    let cmd = SessionCommand::Shutdown { grace_ms: grace };
                    if let Some(session) = self.session.as_mut() {
                        if let Err(e) = send_session_command(&mut session.stream, &cmd) {
                            self.log("ERROR", &format!("send shutdown to session: {e}"));
                        }
                    }
                } else {
                    self.spawn_pending_tasks();
                    self.spawn_display_setup();
                }
            }
            SessionEvent::Pong => {}
            SessionEvent::Spawned { id, pid } => {
                let op_started = if let Some(op) = self.pending_ops.get_mut(&id) {
                    op.spawned = true;
                    Some(op.action.clone())
                } else {
                    None
                };
                if let Some(action) = op_started {
                    self.log(
                        "INFO",
                        &format!("{action} operation {id} started pid={pid}"),
                    );
                    return;
                }
                let msg = if let Some(t) = self.tasks.iter_mut().find(|t| t.cfg.id == id) {
                    t.state = "running".into();
                    t.pid = Some(pid);
                    t.failure_streak = 0;
                    Some(format!("task {id} started pid={pid}"))
                } else {
                    None
                };
                if let Some(msg) = msg {
                    self.log("INFO", &msg);
                }
                self.write_state();
            }
            SessionEvent::Exited { id, code, signal } => {
                let op_done = if let Some(op) = self.pending_ops.get_mut(&id) {
                    op.completion = Some(OpCompletion { code, signal });
                    Some(op.action.clone())
                } else {
                    None
                };
                if let Some(action) = op_done {
                    if action == "display-setup" {
                        self.pending_ops.remove(&id);
                    }
                    self.log(
                        "INFO",
                        &format!("{action} operation {id} exited code={code:?} signal={signal:?}"),
                    );
                    return;
                }
                let mut log_msg = None;
                if let Some(t) = self.tasks.iter_mut().find(|t| t.cfg.id == id) {
                    t.pid = None;
                    t.last_exit = Some(ExitReport { code, signal });
                    if self.shutting_down {
                        t.state = "stopped".into();
                        t.restart_at = None;
                        self.log(
                            "INFO",
                            &format!(
                                "task {id} exited during shutdown code={code:?} signal={signal:?}"
                            ),
                        );
                        self.write_state();
                        return;
                    }
                    let failed = signal.is_some() || code != Some(0);
                    let should_restart = !self.shutting_down
                        && match t.cfg.restart {
                            RestartPolicy::Never => false,
                            RestartPolicy::Always => true,
                            RestartPolicy::OnFailure => failed,
                        };
                    if failed {
                        t.failure_streak = t.failure_streak.saturating_add(1);
                    } else {
                        t.failure_streak = 0;
                    }
                    let mut restart_note = String::new();
                    if should_restart {
                        t.state = "restarting".into();
                        t.restarts = t.restarts.saturating_add(1);
                        let factor = 1u64
                            .checked_shl(t.failure_streak.min(5) as u32)
                            .unwrap_or(1);
                        let delay = Duration::from_millis(
                            t.cfg.restart_backoff_ms.saturating_mul(factor).min(30_000),
                        );
                        t.restart_at = Some(Instant::now() + delay);
                        restart_note = format!(" (restarting in {} ms)", delay.as_millis());
                    } else {
                        t.state = if failed {
                            "failed".into()
                        } else {
                            "exited".into()
                        };
                    }
                    log_msg = Some(format!(
                        "task {id} exited code={code:?} signal={signal:?}{restart_note}"
                    ));
                }
                if let Some(msg) = log_msg {
                    self.log("INFO", &msg);
                }
                self.write_state();
            }
            SessionEvent::Status { .. } => {}
            SessionEvent::ShutdownComplete => {
                self.log("INFO", "session supervisor reported shutdown complete");
                self.session_state = "stopping".into();
                self.write_state();
            }
            SessionEvent::Error { message } => {
                self.log("ERROR", &format!("session error: {message}"));
                for op in self.pending_ops.values_mut() {
                    if !op.spawned && op.completion.is_none() && op.error.is_none() {
                        op.error = Some(message.clone());
                    }
                }
                self.session_error = Some(message);
                self.write_state();
            }
        }
    }

    fn drain_session_events(&mut self) {
        let mut events = Vec::new();
        let mut decode_errs = Vec::new();
        let mut recv_err: Option<String> = None;
        let alive;
        {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            let fd = session.stream.as_raw_fd();
            alive = match recv_available(fd, &mut session.read_buf) {
                Ok(v) => v,
                Err(e) => {
                    recv_err = Some(e);
                    false
                }
            };
            loop {
                let Some(pos) = session.read_buf.iter().position(|&b| b == b'\n') else {
                    break;
                };
                let line: Vec<u8> = session.read_buf.drain(..=pos).collect();
                let line = &line[..line.len() - 1];
                if line.is_empty() {
                    continue;
                }
                match serde_json::from_slice::<SessionEvent>(line) {
                    Ok(ev) => events.push(ev),
                    Err(e) => decode_errs.push(format!("decode session event: {e}")),
                }
            }
        }
        if let Some(e) = recv_err {
            self.log("ERROR", &e);
        }
        for e in decode_errs {
            self.log("ERROR", &e);
        }
        for ev in events {
            self.handle_session_event(ev);
        }
        if !alive {
            self.log("WARN", "session control socket closed by helper");
            self.session_state = "exited".into();
            self.write_state();
        }
    }

    fn reap_session(&mut self) {
        let exited = match self.session.as_mut() {
            Some(s) => match s.child.try_wait() {
                Ok(Some(st)) => Some((st, s.pid)),
                Ok(None) => None,
                Err(_) => None,
            },
            None => None,
        };
        if let Some((status, pid)) = exited {
            self.log(
                "INFO",
                &format!("session helper pid={pid} exited status={status}"),
            );
            self.session = None;
            self.stop_all_presenters("Android session exited");
            self.drop_controller();
            if self.shutting_down {
                self.session_state = "stopped".into();
                for t in self.tasks.iter_mut() {
                    if matches!(
                        t.state.as_str(),
                        "running" | "starting" | "restarting" | "pending"
                    ) {
                        t.pid = None;
                        t.restart_at = None;
                        t.state = "stopped".into();
                    }
                }
                self.write_state();
            } else if self.stopping_for_idle || !self.session_desired {
                self.finish_idle_shutdown("session helper exited");
            } else {
                self.session_state = "exited".into();
                for t in self.tasks.iter_mut() {
                    if matches!(t.state.as_str(), "running" | "starting" | "restarting") {
                        t.pid = None;
                        match t.cfg.restart {
                            RestartPolicy::Never => {
                                t.state = "exited".into();
                            }
                            RestartPolicy::Always | RestartPolicy::OnFailure => {
                                t.state = "pending".into();
                                t.restart_at = None;
                            }
                        }
                    }
                }
                self.schedule_session_restart();
                self.write_state();
            }
        }
    }

    fn staging_root(&self) -> PathBuf {
        self.layout.data_dir.join(".droidlayer-staging")
    }

    fn clean_staging_root(&mut self) {
        let root = self.staging_root();
        if root.exists() {
            if let Err(e) = fs::remove_dir_all(&root) {
                self.log("WARN", &format!("clean {}: {e}", root.display()));
            }
        }
    }

    fn ensure_staging_dir(&mut self, id: &str) -> Result<PathBuf, String> {
        let root = self.staging_root();
        fs::create_dir_all(&root)
            .map_err(|e| format!("create staging root {}: {e}", root.display()))?;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod staging root: {e}"))?;
        let dir = root.join(id);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("create staging dir {}: {e}", dir.display()))?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod staging dir: {e}"))?;
        Ok(dir)
    }

    fn cleanup_staging_dir(&mut self, dir: &Path) {
        if let Err(e) = fs::remove_dir_all(dir) {
            if e.kind() != std::io::ErrorKind::NotFound {
                self.log("WARN", &format!("remove staging {}: {e}", dir.display()));
            }
        }
    }

    fn allocate_op_id(&mut self, action: &str) -> String {
        self.next_op_seq = self.next_op_seq.saturating_add(1);
        format!("{action}-{}-{}", std::process::id(), self.next_op_seq)
    }

    fn reset_tasks_for_next_session(&mut self) {
        for t in self.tasks.iter_mut() {
            t.pid = None;
            t.restart_at = None;
            t.failure_streak = 0;
            t.last_exit = None;
            t.state = "pending".into();
        }
    }

    /// Start the GPU daemons and Android session if they are not already
    /// running, then wait until the sandbox is ready for control operations.
    fn ensure_android_session(&mut self, timeout: Duration) -> Result<(), String> {
        if self.shutting_down || STOP_REQUESTED.load(Ordering::Relaxed) {
            return Err("daemon is shutting down".into());
        }
        self.session_desired = true;
        self.idle_deadline = None;
        let deadline = Instant::now() + timeout;
        loop {
            if self.session.as_ref().map(|s| s.ready).unwrap_or(false) {
                return Ok(());
            }
            if self.shutting_down || STOP_REQUESTED.load(Ordering::Relaxed) {
                return Err("daemon is shutting down".into());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "Android session is not ready (state={})",
                    self.session_state
                ));
            }
            self.drain_session_events();
            self.reap_session();
            if self.session.is_none() && !self.stopping_for_idle {
                let restart_due = match self.session_restart_at {
                    Some(at) => Instant::now() >= at,
                    None => true,
                };
                if restart_due {
                    self.session_restart_at = None;
                    self.session_backoff_ms = 500;
                    self.ensure_gpu_daemon();
                    self.ensure_audio_bridge();
                    self.refresh_host_network();
                    self.start_session();
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn schedule_idle_shutdown(&mut self) {
        if self.shutting_down || !self.cfg.daemon.android_on_demand {
            return;
        }
        if self.session.is_none()
            || !self.presenters.is_empty()
            || !self.pending_ops.is_empty()
            || self.stopping_for_idle
        {
            return;
        }
        self.session_desired = false;
        if self.idle_deadline.is_none() {
            let delay = self.cfg.daemon.idle_shutdown_ms;
            if delay == 0 {
                self.begin_idle_stop("no active app or operation");
            } else {
                self.idle_deadline = Some(Instant::now() + Duration::from_millis(delay));
                self.log(
                    "INFO",
                    &format!("Android session idle; stopping in {delay} ms unless an app starts"),
                );
            }
        }
    }

    fn begin_idle_stop(&mut self, reason: &str) {
        if self.shutting_down || self.session.is_none() || self.stopping_for_idle {
            return;
        }
        self.session_desired = false;
        self.idle_deadline = None;
        self.stopping_for_idle = true;
        self.log("INFO", &format!("stopping Android session ({reason})"));
        let grace = self.cfg.daemon.shutdown_grace_ms;
        if let Some(session) = self.session.as_mut() {
            if session.ready {
                let cmd = SessionCommand::Shutdown { grace_ms: grace };
                if let Err(e) = send_session_command(&mut session.stream, &cmd) {
                    self.log("ERROR", &format!("send idle shutdown to session: {e}"));
                }
            }
        }
        self.session_state = "stopping".into();
        self.idle_stop_deadline = Some(Instant::now() + Duration::from_millis(grace + 2500));
        self.write_state();
    }

    fn finish_idle_shutdown(&mut self, reason: &str) {
        self.stopping_for_idle = false;
        self.idle_stop_deadline = None;
        self.session_restart_at = None;
        self.session_backoff_ms = 500;
        self.reset_tasks_for_next_session();
        self.stop_all_presenters("Android session stopped");
        self.drop_controller();
        let restart_wanted = self.session_desired && !self.shutting_down;
        if !restart_wanted {
            self.stop_gpu_daemon(reason);
        }
        self.session_state = if restart_wanted {
            "starting".into()
        } else {
            "idle".into()
        };
        self.log("INFO", &format!("Android session stopped ({reason})"));
        self.write_state();
    }

    fn maybe_idle_shutdown(&mut self) {
        if self.shutting_down || !self.cfg.daemon.android_on_demand {
            return;
        }
        if let Some(deadline) = self.idle_deadline {
            if Instant::now() >= deadline
                && self.presenters.is_empty()
                && self.pending_ops.is_empty()
            {
                self.begin_idle_stop("idle timeout");
            }
        }
        if self.stopping_for_idle && self.session.is_some() {
            if let Some(dl) = self.idle_stop_deadline {
                if Instant::now() >= dl {
                    self.log(
                        "WARN",
                        "idle shutdown grace expired; forcing session termination",
                    );
                    self.force_kill_session();
                    self.finish_idle_shutdown("idle shutdown grace expired");
                }
            }
        }
    }

    fn spawn_op_task(
        &mut self,
        id: &str,
        action: &str,
        script: &str,
        args: Vec<String>,
    ) -> Result<(), String> {
        let mut argv = vec![
            "-c".to_string(),
            script.to_string(),
            "droidlayer".to_string(),
        ];
        argv.extend(args);
        let task = TaskSpec {
            id: id.to_string(),
            program: "/system/bin/sh".to_string(),
            args: argv,
            env: Default::default(),
            profile: TaskProfile::System,
            uid: None,
            gid: None,
            property_permissions: Vec::new(),
            child_property_permissions: std::collections::BTreeMap::new(),
            capabilities: Vec::new(),
            interfaces: Vec::new(),
            sockets: Vec::new(),
            stdio: StdioMode::Inherit,
        };
        self.pending_ops.insert(
            id.to_string(),
            PendingOp {
                action: action.to_string(),
                spawned: false,
                completion: None,
                error: None,
            },
        );
        let cmd = SessionCommand::Spawn { task };
        let sent = match self.session.as_mut() {
            Some(session) if session.ready => send_session_command(&mut session.stream, &cmd),
            Some(_) => Err("Android session is not ready".into()),
            None => Err("Android session is not running".into()),
        };
        if let Err(e) = sent {
            self.pending_ops.remove(id);
            return Err(e);
        }
        self.log("INFO", &format!("requested {action} operation {id}"));
        Ok(())
    }

    fn kill_op_task(&mut self, id: &str) {
        if let Some(session) = self.session.as_mut() {
            let cmd = SessionCommand::Kill { id: id.to_string() };
            let _ = send_session_command(&mut session.stream, &cmd);
        }
    }

    fn wait_for_op(&mut self, id: &str, timeout: Duration) -> Result<OpCompletion, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(op) = self.pending_ops.get(id) {
                if let Some(completion) = &op.completion {
                    let completion = completion.clone();
                    self.pending_ops.remove(id);
                    return Ok(completion);
                }
                if let Some(error) = &op.error {
                    let error = error.clone();
                    self.pending_ops.remove(id);
                    return Err(error);
                }
            } else {
                return Err(format!("operation {id} was lost"));
            }
            self.drain_session_events();
            self.reap_session();
            if let Some(op) = self.pending_ops.get(id) {
                if let Some(completion) = &op.completion {
                    let completion = completion.clone();
                    self.pending_ops.remove(id);
                    return Ok(completion);
                }
                if let Some(error) = &op.error {
                    let error = error.clone();
                    self.pending_ops.remove(id);
                    return Err(error);
                }
            } else {
                return Err(format!("operation {id} was lost"));
            }
            if !self.session.as_ref().map(|s| s.ready).unwrap_or(false) {
                self.pending_ops.remove(id);
                return Err(format!(
                    "Android session stopped while running operation {id}"
                ));
            }
            if self.shutting_down || STOP_REQUESTED.load(Ordering::Relaxed) {
                self.kill_op_task(id);
                self.pending_ops.remove(id);
                return Err("daemon is shutting down".into());
            }
            if Instant::now() >= deadline {
                self.kill_op_task(id);
                self.pending_ops.remove(id);
                return Err(format!("operation {id} timed out"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn read_op_output(path: &Path) -> String {
        const MAX_OUTPUT: usize = 256 * 1024;
        match fs::read(path) {
            Ok(bytes) => {
                if bytes.len() <= MAX_OUTPUT {
                    String::from_utf8_lossy(&bytes).into_owned()
                } else {
                    let tail = &bytes[bytes.len() - MAX_OUTPUT..];
                    format!(
                        "[output truncated to last {MAX_OUTPUT} bytes]
{}",
                        String::from_utf8_lossy(tail)
                    )
                }
            }
            Err(_) => String::new(),
        }
    }

    fn summarize_output(output: &str) -> String {
        let line = output
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        if line.chars().count() > 300 {
            format!("{}...", line.chars().take(300).collect::<String>())
        } else {
            line.to_string()
        }
    }

    fn validate_package_name(package: &str) -> Result<(), String> {
        desktop::validate_package_name(package)
    }

    fn validate_component_arg(activity: &str) -> Result<(), String> {
        if activity.is_empty()
            || activity.len() > 255
            || activity == "."
            || activity.contains("..")
            || !activity
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '$' | '/'))
        {
            return Err(format!("invalid activity component {activity:?}"));
        }
        Ok(())
    }

    fn compose_component(package: &str, activity: Option<&str>) -> Result<Option<String>, String> {
        let Some(activity) = activity else {
            return Ok(None);
        };
        Self::validate_component_arg(activity)?;
        if activity.contains('/') {
            let Some((left, right)) = activity.split_once('/') else {
                return Err(format!("invalid activity component {activity:?}"));
            };
            if left.is_empty() || right.is_empty() || right == "." {
                return Err(format!("invalid activity component {activity:?}"));
            }
            return Ok(Some(activity.to_string()));
        }
        let class = if activity.starts_with('.') || activity.contains('.') {
            activity.to_string()
        } else {
            format!(".{activity}")
        };
        Ok(Some(format!("{package}/{class}")))
    }

    fn handle_install(&mut self, apk_path: &str) -> ControlResponse {
        let resolved = match fs::canonicalize(apk_path) {
            Ok(p) => p,
            Err(e) => return ControlResponse::error(format!("install: {apk_path}: {e}")),
        };
        let md = match fs::metadata(&resolved) {
            Ok(md) => md,
            Err(e) => return ControlResponse::error(format!("install: stat package: {e}")),
        };
        if !md.is_file() {
            return ControlResponse::error(format!(
                "install: {} is not a regular file",
                resolved.display()
            ));
        }
        let id = self.allocate_op_id("install");
        let stage_dir = match self.ensure_staging_dir(&id) {
            Ok(d) => d,
            Err(e) => return ControlResponse::error(format!("install: {e}")),
        };
        let staged = match stage_package(&resolved, &stage_dir) {
            Ok(staged) => staged,
            Err(e) => {
                self.cleanup_staging_dir(&stage_dir);
                return ControlResponse::error(format!("install preflight failed: {e}"));
            }
        };
        let info = staged.base_info;
        let pf = staged.base_preflight;
        let split_count = staged.split_apks.len();
        if let Err(e) = self.ensure_android_session(Duration::from_secs(60)) {
            self.cleanup_staging_dir(&stage_dir);
            return ControlResponse::error(format!("install: {e}"));
        }
        let output_host = stage_dir.join("output");
        let guest_dir = format!("/data/.droidlayer-staging/{id}");
        let guest_apk = format!("{guest_dir}/base.apk");
        let guest_output = format!("{guest_dir}/output");
        let script = if split_count == 0 {
            r#"out="$1"; apk="$2"; exec >"$out" 2>&1
i=0
while [ "$(/system/bin/getprop sys.boot_completed 2>/dev/null)" != "1" ]; do
  i=$((i + 1))
  if [ "$i" -ge 2400 ]; then echo "timed out waiting for sys.boot_completed"; exit 1; fi
  sleep 0.05
done
echo "Installing $apk"
exec /system/bin/cmd package install -r --user 0 "$apk"
"#
        } else {
            r#"out="$1"; apkdir="$2"; exec >"$out" 2>&1
i=0
while [ "$(/system/bin/getprop sys.boot_completed 2>/dev/null)" != "1" ]; do
  i=$((i + 1))
  if [ "$i" -ge 2400 ]; then echo "timed out waiting for sys.boot_completed"; exit 1; fi
  sleep 0.05
done
echo "Installing split bundle from $apkdir"
create_out=$(/system/bin/cmd package install-create -r --user 0)
echo "$create_out"
session=${create_out##*[}
session=${session%%]*}
case "$session" in
  ''|*[!0-9]*) echo "failed to create install session"; exit 1;;
esac
for apk in "$apkdir"/base.apk "$apkdir"/split-*.apk; do
  [ -f "$apk" ] || continue
  name=${apk##*/}
  echo "Writing $name"
  /system/bin/cmd package install-write "$session" "$name" "$apk" || {
    /system/bin/cmd package install-abandon "$session" >/dev/null 2>&1
    exit 1
  }
done
exec /system/bin/cmd package install-commit "$session"
"#
        };
        let task_args = if split_count == 0 {
            vec![guest_output, guest_apk]
        } else {
            vec![guest_output, guest_dir]
        };
        if let Err(e) = self.spawn_op_task(&id, "install", script, task_args) {
            self.cleanup_staging_dir(&stage_dir);
            return ControlResponse::error(format!("install: {e}"));
        }
        let completion = match self.wait_for_op(&id, Duration::from_secs(140)) {
            Ok(c) => c,
            Err(e) => {
                self.cleanup_staging_dir(&stage_dir);
                return ControlResponse::error(format!("install: {e}"));
            }
        };
        let output = Self::read_op_output(&output_host);
        self.cleanup_staging_dir(&stage_dir);
        let result = OperationResult {
            action: "install".into(),
            exit_code: completion.code,
            signal: completion.signal,
            output: output.clone(),
        };
        let success = completion.code == Some(0)
            && completion.signal.is_none()
            && output.contains("Success")
            && !output.contains("Failure [");
        if success {
            let executable = match std::env::current_exe()
                .map_err(|e| format!("current_exe: {e}"))
                .and_then(|p| desktop::resolve_cli_executable(&p))
            {
                Ok(p) => p,
                Err(e) => {
                    let err = format!(
                        "installed package {} but cannot resolve droidlayer CLI executable: {e}",
                        pf.package_name
                    );
                    self.log("ERROR", &err);
                    return ControlResponse::failed_operation(err, result);
                }
            };
            let shortcut =
                match desktop::sync_installed_app(&info, &self.cfg.config_path, &executable) {
                    Ok(outcome) => outcome,
                    Err(e) => {
                        let err = format!(
                            "installed package {} but failed to synchronize desktop shortcut: {e}",
                            pf.package_name
                        );
                        self.log("ERROR", &err);
                        return ControlResponse::failed_operation(err, result);
                    }
                };
            let label = info
                .application_label
                .clone()
                .unwrap_or_else(|| pf.package_name.clone());
            let msg = format!("installed {label}");
            desktop::refresh_desktop_caches();
            self.log(
                "INFO",
                &format!(
                    "{msg} ({}) from {} ({} format, {split_count} split(s); shortcut: {})",
                    pf.package_name,
                    resolved.display(),
                    staged.format.label(),
                    shortcut.describe()
                ),
            );
            ControlResponse {
                ok: true,
                error: None,
                message: Some(msg),
                status: None,
                result: Some(result),
            }
        } else {
            let summary = Self::summarize_output(&output);
            let err = if summary.is_empty() {
                format!(
                    "package install failed (exit={:?} signal={:?})",
                    completion.code, completion.signal
                )
            } else {
                format!(
                    "package install failed (exit={:?} signal={:?}): {summary}",
                    completion.code, completion.signal
                )
            };
            self.log("ERROR", &format!("{err} for {}", pf.package_name));
            ControlResponse::failed_operation(err, result)
        }
    }

    fn component_cache_path(&self, package: &str) -> PathBuf {
        self.layout
            .data_dir
            .join(".droidlayer-components")
            .join(package)
    }

    fn load_cached_component(&self, package: &str) -> Option<String> {
        let raw = fs::read_to_string(self.component_cache_path(package)).ok()?;
        let component = raw.trim();
        if !component.is_empty() && component.contains('/') && !component.contains('\n') {
            Some(component.to_string())
        } else {
            None
        }
    }

    fn store_cached_component(&self, package: &str, component: &str) {
        let component = component.trim();
        if component.is_empty() || !component.contains('/') || component.contains('\n') {
            return;
        }
        let path = self.component_cache_path(package);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, format!("{component}\n"));
    }

    fn handle_launch(&mut self, package: &str, activity: Option<&str>) -> ControlResponse {
        if let Err(e) = Self::validate_package_name(package) {
            return ControlResponse::error(format!("launch: {e}"));
        }
        let component = match Self::compose_component(package, activity) {
            Ok(c) => c,
            Err(e) => return ControlResponse::error(format!("launch: {e}")),
        };
        if let Err(e) = self.ensure_android_session(Duration::from_secs(60)) {
            return ControlResponse::error(format!("launch: {e}"));
        }
        let id = self.allocate_op_id("launch");
        let stage_dir = match self.ensure_staging_dir(&id) {
            Ok(d) => d,
            Err(e) => return ControlResponse::error(format!("launch: {e}")),
        };
        let output_host = stage_dir.join("output");
        let guest_dir = format!("/data/.droidlayer-staging/{id}");
        let guest_output = format!("{guest_dir}/output");
        let cached_component = if component.is_none() {
            self.load_cached_component(package)
        } else {
            None
        };
        let component_arg = component
            .clone()
            .or_else(|| cached_component.clone())
            .unwrap_or_else(|| "-".to_string());
        let script = r#"out="$1"; pkg="$2"; component="$3"; exec >"$out" 2>&1
i=0
while [ "$(/system/bin/getprop sys.boot_completed 2>/dev/null)" != "1" ]; do
  i=$((i + 1))
  if [ "$i" -ge 2400 ]; then echo "timed out waiting for sys.boot_completed"; exit 1; fi
  sleep 0.05
done
if [ "$component" = "-" ]; then
  # sys.boot_completed can become visible just before the package service
  # has fully published launcher resolutions on a cold on-demand boot.
  i=0
  while :; do
    component=$(/system/bin/cmd package resolve-activity --brief --user 0 -c android.intent.category.LAUNCHER "$pkg" 2>/dev/null | tail -n 1)
    if [ -n "$component" ] && [ "$component" != "No activity found" ]; then
      break
    fi
    i=$((i + 1))
    if [ "$i" -ge 50 ]; then
      echo "no launcher activity found for package $pkg"; exit 1
    fi
    sleep 0.2
  done
fi
echo "Launching $component"
echo "Status: ok"
exit 0
"#;
        if let Err(e) = self.spawn_op_task(
            &id,
            "launch",
            script,
            vec![guest_output, package.to_string(), component_arg],
        ) {
            self.cleanup_staging_dir(&stage_dir);
            self.stop_presenters_for_package(package, "launch request failed");
            return ControlResponse::error(format!("launch: {e}"));
        }
        let completion = match self.wait_for_op(&id, Duration::from_secs(80)) {
            Ok(c) => c,
            Err(e) => {
                self.cleanup_staging_dir(&stage_dir);
                return ControlResponse::error(format!("launch: {e}"));
            }
        };
        let output = Self::read_op_output(&output_host);
        self.cleanup_staging_dir(&stage_dir);
        let result = OperationResult {
            action: "launch".into(),
            exit_code: completion.code,
            signal: completion.signal,
            output: output.clone(),
        };
        let success = completion.code == Some(0)
            && completion.signal.is_none()
            && output.contains("Status: ok");
        if success {
            let resolved = output
                .lines()
                .find_map(|line| line.strip_prefix("Launching "))
                .map(str::trim)
                .filter(|line| line.contains('/'))
                .map(str::to_string);
            if let Some(resolved) = resolved.as_ref() {
                self.store_cached_component(package, resolved);
            }
            let target = component
                .or(cached_component)
                .or(resolved)
                .unwrap_or_else(|| package.to_string());
            let launch_title = match desktop::installed_app_title(package) {
                Ok(Some(t)) => t,
                _ => String::new(),
            };
            let (display_id, _task_id) =
                match self.request_controller_launch(package, &target, &launch_title) {
                    Ok(v) => v,
                    Err(e) => {
                        let err = format!("activity launch failed: {e}");
                        self.log("ERROR", &format!("{err} for {package}"));
                        return ControlResponse::failed_operation(err, result);
                    }
                };
            let msg = format!("launched {target} on display {display_id}");
            self.log("INFO", &msg);
            ControlResponse {
                ok: true,
                error: None,
                message: Some(msg),
                status: None,
                result: Some(result),
            }
        } else {
            self.stop_presenters_for_package(package, "activity launch failed");
            let summary = Self::summarize_output(&output);
            let err = if summary.is_empty() {
                format!(
                    "activity launch failed (exit={:?} signal={:?})",
                    completion.code, completion.signal
                )
            } else {
                format!(
                    "activity launch failed (exit={:?} signal={:?}): {summary}",
                    completion.code, completion.signal
                )
            };
            self.log("ERROR", &format!("{err} for {package}"));
            ControlResponse::failed_operation(err, result)
        }
    }

    fn handle_uninstall(&mut self, package: &str, keep_data: bool) -> ControlResponse {
        if let Err(e) = Self::validate_package_name(package) {
            return ControlResponse::error(format!("uninstall: {e}"));
        }
        if let Err(e) = self.ensure_android_session(Duration::from_secs(60)) {
            return ControlResponse::error(format!("uninstall: {e}"));
        }
        let id = self.allocate_op_id("uninstall");
        let stage_dir = match self.ensure_staging_dir(&id) {
            Ok(d) => d,
            Err(e) => return ControlResponse::error(format!("uninstall: {e}")),
        };
        let output_host = stage_dir.join("output");
        let guest_dir = format!("/data/.droidlayer-staging/{id}");
        let guest_output = format!("{guest_dir}/output");
        let script = r#"out="$1"; pkg="$2"; exec >"$out" 2>&1
i=0
while [ "$(/system/bin/getprop sys.boot_completed 2>/dev/null)" != "1" ]; do
  i=$((i + 1))
  if [ "$i" -ge 2400 ]; then echo "timed out waiting for sys.boot_completed"; exit 1; fi
  sleep 0.05
done
echo "Uninstalling $pkg"
if [ "$3" = "keep" ]; then
  exec /system/bin/cmd package uninstall -k "$pkg"
else
  exec /system/bin/cmd package uninstall "$pkg"
fi
"#;
        let keep_arg = if keep_data { "keep" } else { "" }.to_string();
        if let Err(e) = self.spawn_op_task(
            &id,
            "uninstall",
            script,
            vec![guest_output, package.to_string(), keep_arg],
        ) {
            self.cleanup_staging_dir(&stage_dir);
            return ControlResponse::error(format!("uninstall: {e}"));
        }
        let completion = match self.wait_for_op(&id, Duration::from_secs(80)) {
            Ok(c) => c,
            Err(e) => {
                self.cleanup_staging_dir(&stage_dir);
                return ControlResponse::error(format!("uninstall: {e}"));
            }
        };
        let output = Self::read_op_output(&output_host);
        self.cleanup_staging_dir(&stage_dir);
        let result = OperationResult {
            action: "uninstall".into(),
            exit_code: completion.code,
            signal: completion.signal,
            output: output.clone(),
        };
        let pm_success = completion.code == Some(0)
            && completion.signal.is_none()
            && output.contains("Success")
            && !output.contains("Failure [");
        if pm_success {
            let label = desktop::installed_app_title(package)
                .ok()
                .flatten()
                .unwrap_or_else(|| package.to_string());
            let shortcut = match desktop::remove_app(package) {
                Ok(outcome) => outcome,
                Err(e) => {
                    let err = format!(
                        "uninstalled package {package} but failed to remove desktop shortcut: {e}"
                    );
                    self.log("ERROR", &err);
                    return ControlResponse::failed_operation(err, result);
                }
            };
            self.stop_presenters_for_package(package, "application uninstalled");
            desktop::refresh_desktop_caches();
            let msg = format!("uninstalled {label}");
            self.log(
                "INFO",
                &format!("{msg} ({package}; shortcut: {})", shortcut.describe()),
            );
            ControlResponse {
                ok: true,
                error: None,
                message: Some(msg),
                status: None,
                result: Some(result),
            }
        } else {
            let summary = Self::summarize_output(&output);
            let err = if summary.is_empty() {
                format!(
                    "package uninstall failed (exit={:?} signal={:?})",
                    completion.code, completion.signal
                )
            } else {
                format!(
                    "package uninstall failed (exit={:?} signal={:?}): {summary}",
                    completion.code, completion.signal
                )
            };
            self.log("ERROR", &format!("{err} for {package}"));
            ControlResponse::failed_operation(err, result)
        }
    }

    fn handle_list_apps(&mut self, user_only: bool) -> ControlResponse {
        if let Err(e) = self.ensure_android_session(std::time::Duration::from_secs(60)) {
            return ControlResponse::error(format!("applications: {e}"));
        }
        let id = self.allocate_op_id("list-apps");
        let stage_dir = match self.ensure_staging_dir(&id) {
            Ok(d) => d,
            Err(e) => return ControlResponse::error(format!("applications: {e}")),
        };
        let guest_output = format!("/data/.droidlayer-staging/{id}/output");
        let output_host = stage_dir.join("output");
        let script = if user_only {
            r#"out="$1"; exec >"$out" 2>&1
i=0
while [ "$i" -lt 45 ]; do
  /system/bin/cmd package list packages -3 && exit 0
  i=$((i + 1))
  /system/bin/sleep 1 2>/dev/null || sleep 1
done
exit 20
"#
        } else {
            r#"out="$1"; exec >"$out" 2>&1
i=0
while [ "$i" -lt 45 ]; do
  /system/bin/cmd package list packages && exit 0
  i=$((i + 1))
  /system/bin/sleep 1 2>/dev/null || sleep 1
done
exit 20
"#
        };
        if let Err(e) = self.spawn_op_task(&id, "list-apps", script, vec![guest_output]) {
            self.cleanup_staging_dir(&stage_dir);
            return ControlResponse::error(format!("applications: {e}"));
        }
        let completion = match self.wait_for_op(&id, std::time::Duration::from_secs(60)) {
            Ok(c) => c,
            Err(e) => {
                self.cleanup_staging_dir(&stage_dir);
                return ControlResponse::error(format!("applications: {e}"));
            }
        };
        let output = Self::read_op_output(&output_host);
        self.cleanup_staging_dir(&stage_dir);
        if completion.code == Some(0) {
            let mut packages: Vec<String> = output
                .lines()
                .filter_map(|line| line.trim().strip_prefix("package:"))
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect();
            packages.sort();
            packages.dedup();
            let mut listed = packages.join("\n");
            if !listed.is_empty() {
                listed.push('\n');
            }
            ControlResponse {
                ok: true,
                error: None,
                message: Some(listed),
                status: None,
                result: None,
            }
        } else {
            ControlResponse::error(format!("applications: exit={:?}", completion.code))
        }
    }

    fn handle_gsf_id(&mut self) -> ControlResponse {
        if let Err(e) = self.ensure_android_session(std::time::Duration::from_secs(60)) {
            return ControlResponse::error(format!("gsf-id: {e}"));
        }
        let id = self.allocate_op_id("gsf-id");
        let stage_dir = match self.ensure_staging_dir(&id) {
            Ok(d) => d,
            Err(e) => return ControlResponse::error(format!("gsf-id: {e}")),
        };
        let guest_output = format!("/data/.droidlayer-staging/{id}/output");
        let output_host = stage_dir.join("output");
        let script = r#"out="$1"; exec >"$out" 2>&1
i=0
while [ "$i" -lt 30 ]; do
  for db in /data/user/0/com.google.android.gms/databases/gservices.db /data/data/com.google.android.gms/databases/gservices.db /data/user/0/com.google.android.gsf/databases/gservices.db /data/data/com.google.android.gsf/databases/gservices.db; do
    if [ -f "$db" ]; then
      value=$(/system/bin/sqlite3 "$db" "select value from main where name='android_id';" 2>/dev/null)
      if [ -n "$value" ]; then
        printf '%s\n' "$value"
        exit 0
      fi
    fi
  done
  i=$((i + 1))
  /system/bin/sleep 1 2>/dev/null || sleep 1
done
exit 20
"#;
        if let Err(e) = self.spawn_op_task(&id, "gsf-id", script, vec![guest_output]) {
            self.cleanup_staging_dir(&stage_dir);
            return ControlResponse::error(format!("gsf-id: {e}"));
        }
        let completion = match self.wait_for_op(&id, std::time::Duration::from_secs(60)) {
            Ok(c) => c,
            Err(e) => {
                self.cleanup_staging_dir(&stage_dir);
                return ControlResponse::error(format!("gsf-id: {e}"));
            }
        };
        let output = Self::read_op_output(&output_host);
        self.cleanup_staging_dir(&stage_dir);
        let value = output.lines().map(str::trim).find(|line| !line.is_empty());
        if completion.code == Some(0) {
            if let Some(value) = value {
                return ControlResponse::message(value);
            }
        }
        ControlResponse::error(
            "gsf-id: not available yet; launch Android or the Play Store once, then retry",
        )
    }

    fn wm_dir(&self) -> PathBuf {
        self.layout.data_dir.join(".droidlayer-wm")
    }

    fn prepare_wm_dir(&mut self) {
        let dir = self.wm_dir();
        if let Err(e) = fs::create_dir_all(&dir) {
            self.log("WARN", &format!("create wm dir {}: {e}", dir.display()));
            return;
        }
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o777));
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                // portal.sock and clipboard.sock belong to persistent host
                // brokers started before sessions; removing them here breaks
                // the file picker and clipboard until the daemon restarts.
                if name == "controller.sock"
                    || name == "input.sock"
                    || name.starts_with("clipboard-")
                    || name.starts_with("frame-")
                    || name.starts_with("display-")
                    || name.starts_with("back-")
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        // Selected-path grants are appended by the unprivileged picker app.
        // Normalize the shared file so picks work regardless of which uid
        // created it in a previous session, while preserving existing grants.
        let grants = dir.join("fs-grants");
        let existing = fs::read(&grants).unwrap_or_default();
        let _ = fs::remove_file(&grants);
        if fs::write(&grants, existing).is_ok() {
            let _ = fs::set_permissions(&grants, fs::Permissions::from_mode(0o666));
        }
    }

    fn drop_controller(&mut self) {
        self.controller = None;
        self.controller_retry_at = Some(Instant::now() + Duration::from_millis(100));
    }

    fn ensure_controller_connection(&mut self) -> Result<(), String> {
        if self.controller.is_some() {
            return Ok(());
        }
        if let Some(at) = self.controller_retry_at {
            if Instant::now() < at {
                return Err("controller reconnect pending".into());
            }
        }
        let path = self.wm_dir().join("controller.sock");
        match UnixStream::connect(&path) {
            Ok(stream) => {
                let _ = stream.set_nonblocking(true);
                self.controller = Some(ControllerConnection {
                    stream,
                    read_buf: Vec::new(),
                    next_req: 1,
                });
                self.controller_retry_at = None;
                self.log("INFO", "connected to guest window controller");
                Ok(())
            }
            Err(e) => {
                self.controller_retry_at = Some(Instant::now() + Duration::from_millis(100));
                Err(format!("connect {}: {e}", path.display()))
            }
        }
    }

    fn send_controller_line(&mut self, line: &str) -> Result<(), String> {
        let Some(controller) = self.controller.as_mut() else {
            return Err("controller not connected".into());
        };
        let bytes = line.as_bytes();
        let mut offset = 0usize;
        let deadline = Instant::now() + Duration::from_millis(500);
        while offset < bytes.len() {
            match controller.stream.write(&bytes[offset..]) {
                Ok(0) => return Err("controller write zero".into()),
                Ok(n) => offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err("controller write timeout".into());
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("controller write: {e}")),
            }
        }
        Ok(())
    }

    fn handle_controller_line(&mut self, line: &str) {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.is_empty() {
            return;
        }
        match parts[0] {
            "WINDOW" | "UPDATE" => {
                if parts.len() < 6 {
                    return;
                }
                let Ok(display_id) = parts[1].parse::<i64>() else {
                    return;
                };
                let _task_id = parts[2].parse::<i64>().unwrap_or(0);
                let package = parts[3].to_string();
                let title = parts[4].to_string();
                let back = parts[5] == "1";
                let back_path = self.wm_dir().join(format!("back-{display_id}"));
                let _ = fs::write(&back_path, if back { "1\n" } else { "0\n" });
                if parts[0] == "WINDOW" && !self.presenters.contains_key(&display_id) {
                    self.spawn_presenter_for(display_id, &package, &title);
                }
            }
            "REMOVED" => {
                if parts.len() < 2 {
                    return;
                }
                if let Ok(display_id) = parts[1].parse::<i64>() {
                    self.stop_presenter_for(display_id, "Android task removed");
                }
            }
            "LAUNCHED" => {
                if parts.len() < 6 {
                    return;
                }
                let req = parts[1].to_string();
                let ok = parts[2] == "ok";
                let display_id = parts[3].parse::<i64>().unwrap_or(0);
                let task_id = parts[4].parse::<i64>().unwrap_or(0);
                let message = parts[5].to_string();
                self.launch_results.insert(
                    req,
                    ControllerLaunchResult {
                        ok,
                        display_id,
                        task_id,
                        message,
                    },
                );
            }
            "APPS_BEGIN" => {
                self.pending_guest_apps.clear();
            }
            "APP" => {
                if parts.len() < 2 {
                    return;
                }
                let package = parts[1].trim();
                if desktop::validate_package_name(package).is_err() {
                    return;
                }
                let activity = parts
                    .get(2)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty() && *s != "-")
                    .map(ToOwned::to_owned);
                let label = parts
                    .get(3)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let uninstallable = parts.get(4).map(|s| s.trim() == "1").unwrap_or(false);
                self.pending_guest_apps.push(desktop::GuestAppInfo {
                    package_name: package.to_string(),
                    application_label: label,
                    launcher_activity: activity,
                    uninstallable,
                });
            }
            "APPS_END" => {
                let apps = std::mem::take(&mut self.pending_guest_apps);
                let executable = match std::env::current_exe()
                    .map_err(|e| format!("current_exe: {e}"))
                    .and_then(|exe| desktop::resolve_cli_executable(&exe))
                {
                    Ok(exe) => exe,
                    Err(e) => {
                        self.log("WARN", &format!("desktop sync: {e}"));
                        return;
                    }
                };
                let guest_icons = self.wm_dir().join("icons");
                match desktop::sync_guest_apps(
                    &apps,
                    &self.cfg.config_path,
                    &executable,
                    &guest_icons,
                ) {
                    Ok(outcomes) => {
                        let changed: Vec<String> = outcomes
                            .into_iter()
                            .filter(|o| {
                                matches!(
                                    o,
                                    desktop::ShortcutOutcome::Added(_)
                                        | desktop::ShortcutOutcome::Updated(_)
                                        | desktop::ShortcutOutcome::Removed(_)
                                )
                            })
                            .map(|o| o.describe())
                            .collect();
                        if !changed.is_empty() {
                            desktop::refresh_desktop_caches();
                            self.log(
                                "INFO",
                                &format!("desktop shortcuts synchronized: {}", changed.join("; ")),
                            );
                        }
                    }
                    Err(e) => self.log("WARN", &format!("desktop sync failed: {e}")),
                }
            }
            _ => {}
        }
    }

    fn drain_controller(&mut self) {
        if self.controller.is_none() {
            let now = Instant::now();
            if self.controller_retry_at.map(|at| now >= at).unwrap_or(true) {
                let _ = self.ensure_controller_connection();
            }
            if self.controller.is_none() {
                return;
            }
        }
        let mut lines: Vec<String> = Vec::new();
        let mut closed = false;
        if let Some(controller) = self.controller.as_mut() {
            let mut buf = [0u8; 8192];
            loop {
                match controller.stream.read(&mut buf) {
                    Ok(0) => {
                        closed = true;
                        break;
                    }
                    Ok(n) => controller.read_buf.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        closed = true;
                        break;
                    }
                }
            }
            loop {
                let Some(pos) = controller.read_buf.iter().position(|&b| b == b'\n') else {
                    break;
                };
                let line: Vec<u8> = controller.read_buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
                if !line.is_empty() {
                    lines.push(line);
                }
            }
            if controller.read_buf.len() > 1024 * 1024 {
                controller.read_buf.clear();
            }
        }
        for line in lines {
            self.handle_controller_line(&line);
        }
        if closed {
            self.log("WARN", "guest window controller disconnected");
            self.drop_controller();
        }
    }

    fn stop_presenter_for(&mut self, display_id: i64, reason: &str) {
        if let Some(mut presenter) = self.presenters.remove(&display_id) {
            let pid = presenter.child.id();
            let _ = presenter.child.kill();
            let _ = presenter.child.wait();
            self.log(
                "INFO",
                &format!(
                    "stopped presenter pid={pid} for {} display={display_id} ({reason})",
                    presenter.package
                ),
            );
        }
        let _ = fs::remove_file(self.wm_dir().join(format!("display-{display_id}.cfg")));
        let _ = fs::remove_file(self.wm_dir().join(format!("back-{display_id}")));
    }

    fn stop_presenters_for_package(&mut self, package: &str, reason: &str) {
        let ids: Vec<i64> = self
            .presenters
            .iter()
            .filter(|(_, p)| p.package == package)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.stop_presenter_for(id, reason);
        }
    }

    fn stop_all_presenters(&mut self, reason: &str) {
        let ids: Vec<i64> = self.presenters.keys().copied().collect();
        for id in ids {
            self.stop_presenter_for(id, reason);
        }
    }

    fn reap_presenter(&mut self) {
        let mut exited: Vec<(i64, u32, String, std::process::ExitStatus)> = Vec::new();
        for (display_id, presenter) in self.presenters.iter_mut() {
            if let Ok(Some(status)) = presenter.child.try_wait() {
                exited.push((
                    *display_id,
                    presenter.child.id(),
                    presenter.package.clone(),
                    status,
                ));
            }
        }
        for (display_id, pid, package, status) in exited {
            self.presenters.remove(&display_id);
            self.log(
                "INFO",
                &format!(
                    "presenter pid={pid} for {package} display={display_id} exited status={status}"
                ),
            );
            let _ = self.send_controller_line(&format!("CLOSE\t{display_id}\n"));
            let _ = fs::remove_file(self.wm_dir().join(format!("display-{display_id}.cfg")));
            let _ = fs::remove_file(self.wm_dir().join(format!("back-{display_id}")));
            self.schedule_idle_shutdown();
        }
    }

    fn stop_audio_bridge(&mut self, reason: &str) {
        if let Some(mut child) = self.audio_bridge.take() {
            let pid = child.id();
            let _ = child.kill();
            let _ = child.wait();
            self.log(
                "INFO",
                &format!("stopped audio bridge pid={pid} ({reason})"),
            );
        }
    }

    fn stop_gpu_daemon(&mut self, reason: &str) {
        let gpu = self.gpu_daemon.take();
        let allocator = self.allocator_daemon.take();
        for (child, label) in [(gpu, "GPU daemon"), (allocator, "GPU allocator")] {
            if let Some(mut child) = child {
                let pid = child.id();
                let _ = child.kill();
                let _ = child.wait();
                self.log("INFO", &format!("stopped {label} pid={pid} ({reason})"));
            }
        }
    }

    fn reap_gpu_daemon(&mut self) {
        let gpu_exited = self
            .gpu_daemon
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten().map(|s| (child.id(), s)));
        if let Some((pid, status)) = gpu_exited {
            self.gpu_daemon = None;
            self.log(
                "WARN",
                &format!("GPU daemon pid={pid} exited status={status}"),
            );
            self.gpu_retry_at = Some(Instant::now() + Duration::from_secs(2));
        }
        let alloc_exited = self
            .allocator_daemon
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten().map(|s| (child.id(), s)));
        if let Some((pid, status)) = alloc_exited {
            self.allocator_daemon = None;
            self.log(
                "WARN",
                &format!("GPU allocator pid={pid} exited status={status}"),
            );
            self.allocator_retry_at = Some(Instant::now() + Duration::from_secs(2));
        }
        let audio_exited = self
            .audio_bridge
            .as_mut()
            .and_then(|child| child.try_wait().ok().flatten().map(|s| (child.id(), s)));
        if let Some((pid, status)) = audio_exited {
            self.audio_bridge = None;
            self.log(
                "WARN",
                &format!("audio bridge pid={pid} exited status={status}"),
            );
            self.audio_retry_at = Some(Instant::now() + Duration::from_secs(2));
        }
    }

    fn open_daemon_log(&mut self, name: &str) -> Option<File> {
        let path = self.layout.logs_dir.join(name);
        match OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o640)
            .open(&path)
        {
            Ok(file) => Some(file),
            Err(e) => {
                self.log(
                    "ERROR",
                    &format!("GPU daemon: open {}: {e}", path.display()),
                );
                None
            }
        }
    }

    fn ensure_gpu_daemon(&mut self) {
        if !self.cfg.graphics.enabled || self.shutting_down {
            return;
        }
        self.ensure_gpu_server();
        self.ensure_gpu_allocator();
    }

    fn ensure_gpu_server(&mut self) {
        if self.gpu_daemon.is_some() {
            return;
        }
        if let Some(at) = self.gpu_retry_at {
            if Instant::now() < at {
                return;
            }
        }
        self.gpu_retry_at = None;
        let bin = match find_gpu_daemon(&self.cfg) {
            Ok(bin) => bin,
            Err(e) => {
                self.log("ERROR", &format!("GPU daemon unavailable: {e}"));
                self.gpu_retry_at = Some(Instant::now() + Duration::from_secs(5));
                return;
            }
        };
        let socket = self.cfg.graphics.gpu_socket_path.clone();
        if let Some(parent) = socket.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                self.log(
                    "ERROR",
                    &format!("GPU daemon: create {}: {e}", parent.display()),
                );
                return;
            }
        }
        let _ = fs::remove_file(&socket);
        let Some(log) = self.open_daemon_log("gpu-daemon.log") else {
            return;
        };
        let (Ok(stdout), Ok(stderr)) = (log.try_clone(), log.try_clone()) else {
            self.log("ERROR", "GPU daemon: clone log handle failed");
            return;
        };
        let mut command = Command::new(&bin);
        command
            .arg("--socket")
            .arg(&socket)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        if let Some(node) = self.cfg.graphics.resolved_render_node() {
            command.arg("--render-node").arg(node);
        }
        if let Some(selector) = self.cfg.graphics.gpu_selector.as_deref() {
            if !selector.is_empty() {
                command.arg("--gpu").arg(selector);
            }
        }
        match command.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if let Ok(Some(status)) = child.try_wait() {
                        self.log(
                            "ERROR",
                            &format!("GPU daemon pid={pid} exited during startup status={status}"),
                        );
                        self.gpu_retry_at = Some(Instant::now() + Duration::from_secs(2));
                        return;
                    }
                    if socket.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                if !socket.exists() {
                    self.log(
                        "WARN",
                        "GPU daemon socket not ready yet; continuing startup",
                    );
                }
                self.log(
                    "INFO",
                    &format!("started GPU daemon pid={pid} bin={}", bin.display()),
                );
                self.gpu_daemon = Some(child);
            }
            Err(e) => {
                self.log(
                    "ERROR",
                    &format!("GPU daemon: spawn {}: {e}", bin.display()),
                );
                self.gpu_retry_at = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn ensure_gpu_allocator(&mut self) {
        if self.allocator_daemon.is_some() {
            return;
        }
        if let Some(at) = self.allocator_retry_at {
            if Instant::now() < at {
                return;
            }
        }
        self.allocator_retry_at = None;
        let bin = match find_allocator_daemon(&self.cfg) {
            Ok(bin) => bin,
            Err(e) => {
                self.log("ERROR", &format!("GPU allocator unavailable: {e}"));
                self.allocator_retry_at = Some(Instant::now() + Duration::from_secs(5));
                return;
            }
        };
        let socket = self.cfg.graphics.allocator_socket_path.clone();
        if let Some(parent) = socket.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                self.log(
                    "ERROR",
                    &format!("GPU allocator: create {}: {e}", parent.display()),
                );
                return;
            }
        }
        let _ = fs::remove_file(&socket);
        let Some(log) = self.open_daemon_log("gpu-allocator.log") else {
            return;
        };
        let (Ok(stdout), Ok(stderr)) = (log.try_clone(), log.try_clone()) else {
            self.log("ERROR", "GPU allocator: clone log handle failed");
            return;
        };
        let mut command = Command::new(&bin);
        command
            .arg("--socket")
            .arg(&socket)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        if let Some(node) = self.cfg.graphics.resolved_render_node() {
            command.arg("--render-node").arg(node);
        }
        if let Some(selector) = self.cfg.graphics.gpu_selector.as_deref() {
            if !selector.is_empty() {
                command.arg("--gpu").arg(selector);
            }
        }
        match command.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if let Ok(Some(status)) = child.try_wait() {
                        self.log(
                            "ERROR",
                            &format!(
                                "GPU allocator pid={pid} exited during startup status={status}"
                            ),
                        );
                        self.allocator_retry_at = Some(Instant::now() + Duration::from_secs(2));
                        return;
                    }
                    if socket.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                if !socket.exists() {
                    self.log(
                        "WARN",
                        "GPU allocator socket not ready yet; continuing startup",
                    );
                }
                self.log(
                    "INFO",
                    &format!("started GPU allocator pid={pid} bin={}", bin.display()),
                );
                self.allocator_daemon = Some(child);
            }
            Err(e) => {
                self.log(
                    "ERROR",
                    &format!("GPU allocator: spawn {}: {e}", bin.display()),
                );
                self.allocator_retry_at = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn ensure_audio_bridge(&mut self) {
        if !self.cfg.audio.enabled || self.shutting_down || self.audio_bridge.is_some() {
            return;
        }
        if let Some(at) = self.audio_retry_at {
            if Instant::now() < at {
                return;
            }
        }
        self.audio_retry_at = None;
        let bin = match find_audio_bridge(&self.cfg) {
            Ok(bin) => bin,
            Err(e) => {
                self.log("ERROR", &format!("audio bridge unavailable: {e}"));
                self.audio_retry_at = Some(Instant::now() + Duration::from_secs(5));
                return;
            }
        };
        let socket = self.cfg.audio.bridge_socket_path.clone();
        if let Some(parent) = socket.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                self.log(
                    "ERROR",
                    &format!("audio bridge: create {}: {e}", parent.display()),
                );
                return;
            }
        }
        let _ = fs::remove_file(&socket);
        let Some(log) = self.open_daemon_log("audio-bridge.log") else {
            return;
        };
        let (Ok(stdout), Ok(stderr)) = (log.try_clone(), log.try_clone()) else {
            self.log("ERROR", "audio bridge: clone log handle failed");
            return;
        };
        let mut command = Command::new(&bin);
        command
            .arg("--socket")
            .arg(&socket)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        match command.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if let Ok(Some(status)) = child.try_wait() {
                        self.log(
                            "ERROR",
                            &format!(
                                "audio bridge pid={pid} exited during startup status={status}"
                            ),
                        );
                        self.audio_retry_at = Some(Instant::now() + Duration::from_secs(2));
                        return;
                    }
                    if socket.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                if !socket.exists() {
                    self.log(
                        "WARN",
                        "audio bridge socket not ready yet; continuing startup",
                    );
                }
                self.log(
                    "INFO",
                    &format!("started audio bridge pid={pid} bin={}", bin.display()),
                );
                self.audio_bridge = Some(child);
            }
            Err(e) => {
                self.log(
                    "ERROR",
                    &format!("audio bridge: spawn {}: {e}", bin.display()),
                );
                self.audio_retry_at = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn spawn_presenter_for(&mut self, display_id: i64, package: &str, title_hint: &str) {
        if self.presenters.contains_key(&display_id) {
            return;
        }
        let title = if !title_hint.is_empty() {
            title_hint.to_string()
        } else {
            match desktop::installed_app_title(package) {
                Ok(Some(title)) => title,
                Ok(None) => package.to_string(),
                Err(e) => {
                    self.log(
                        "WARN",
                        &format!("presenter: cannot read desktop entry for {package}: {e}"),
                    );
                    package.to_string()
                }
            }
        };
        let bin = match find_presenter_bin() {
            Ok(bin) => bin,
            Err(e) => {
                self.log("ERROR", &format!("presenter unavailable: {e}"));
                return;
            }
        };
        let frame = self
            .layout
            .data_dir
            .join(".droidlayer-display")
            .join("frame.bin");
        let wm_dir = self.wm_dir();
        let display_socket = wm_dir.join(format!("frame-{display_id}.sock"));
        let control = wm_dir.join(format!("display-{display_id}.cfg"));
        let back_file = wm_dir.join(format!("back-{display_id}"));
        let icon_file = wm_dir.join("icons").join(format!("{package}.rgba"));
        let input_socket = wm_dir.join("input.sock");
        let log_path = self.layout.logs_dir.join("presenter.log");
        let log = match OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o640)
            .open(&log_path)
        {
            Ok(file) => file,
            Err(e) => {
                self.log(
                    "ERROR",
                    &format!("presenter: open {}: {e}", log_path.display()),
                );
                return;
            }
        };
        let stdout = match log.try_clone() {
            Ok(file) => file,
            Err(e) => {
                self.log("ERROR", &format!("presenter: clone log handle: {e}"));
                return;
            }
        };
        let stderr = match log.try_clone() {
            Ok(file) => file,
            Err(e) => {
                self.log("ERROR", &format!("presenter: clone log handle: {e}"));
                return;
            }
        };
        let app_id = format!("droidlayer-{package}");
        let mut command = Command::new(&bin);
        command
            .arg("--frame")
            .arg(&frame)
            .arg("--display-socket")
            .arg(&display_socket)
            .arg("--display-id")
            .arg(display_id.to_string())
            .arg("--title")
            .arg(&title)
            .arg("--app-id")
            .arg(&app_id)
            .arg("--control")
            .arg(&control)
            .arg("--input-socket")
            .arg(&input_socket)
            .arg("--back-file")
            .arg(&back_file)
            .arg("--icon-file")
            .arg(&icon_file)
            .arg("--clipboard-socket")
            .arg(wm_dir.join("clipboard.sock"))
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        match command.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.log(
                    "INFO",
                    &format!(
                        "started presenter pid={pid} for {package} display={display_id} title={title:?}"
                    ),
                );
                self.presenters.insert(
                    display_id,
                    PresenterHandle {
                        child,
                        package: package.to_string(),
                    },
                );
            }
            Err(e) => {
                self.log("ERROR", &format!("presenter: spawn {}: {e}", bin.display()));
            }
        }
    }

    fn request_controller_launch(
        &mut self,
        package: &str,
        component: &str,
        title: &str,
    ) -> Result<(i64, i64), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match self.ensure_controller_connection() {
                Ok(()) => break,
                Err(e) => {
                    if Instant::now() >= deadline {
                        return Err(e);
                    }
                    self.drain_session_events();
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        let req = {
            let controller = self.controller.as_mut().unwrap();
            let req = controller.next_req;
            controller.next_req += 1;
            req.to_string()
        };
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let line = format!(
            "LAUNCH\t{req}\t{}\t{}\t{}\n",
            clean(package),
            clean(component),
            clean(title)
        );
        self.send_controller_line(&line)?;
        loop {
            self.drain_controller();
            if let Some(result) = self.launch_results.remove(&req) {
                if result.ok {
                    return Ok((result.display_id, result.task_id));
                }
                return Err(if result.message.is_empty() {
                    "guest controller launch failed".into()
                } else {
                    result.message
                });
            }
            if Instant::now() >= deadline {
                return Err("timed out waiting for guest controller launch".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn refresh_host_network(&mut self) {
        match self.network_publisher.refresh() {
            Ok(true) => {
                self.log("INFO", "published host network configuration");
                self.network_retry_at = Some(Instant::now() + Duration::from_secs(1));
            }
            Ok(false) => {
                self.network_retry_at = Some(Instant::now() + Duration::from_secs(1));
            }
            Err(e) => {
                self.log("WARN", &format!("publish host network config: {e}"));
                self.network_retry_at = Some(Instant::now() + Duration::from_secs(5));
            }
        }
    }

    fn begin_shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.clean_shutdown = false;
        self.session_desired = false;
        self.idle_deadline = None;
        self.stopping_for_idle = false;
        self.idle_stop_deadline = None;
        self.log("INFO", "shutdown requested");
        self.stop_all_presenters("daemon shutdown");
        self.drop_controller();
        self.stop_audio_bridge("daemon shutdown");
        self.stop_gpu_daemon("daemon shutdown");
        let grace = self.cfg.daemon.shutdown_grace_ms;
        if let Some(session) = self.session.as_mut() {
            if session.ready {
                let cmd = SessionCommand::Shutdown { grace_ms: grace };
                if let Err(e) = send_session_command(&mut session.stream, &cmd) {
                    self.log("ERROR", &format!("send shutdown to session: {e}"));
                }
            }
        }
        self.shutdown_deadline = Some(Instant::now() + Duration::from_millis(grace + 2500));
        self.write_state();
    }

    fn force_kill_session(&mut self) {
        if let Some(mut s) = self.session.take() {
            let pid = s.pid as i32;
            self.log(
                "WARN",
                &format!("force killing session process group {pid}"),
            );
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
                libc::kill(pid, libc::SIGKILL);
            }
            let _ = s.child.wait();
            self.session_state = "stopped".into();
        }
    }

    fn maybe_finish_shutdown(&mut self) -> bool {
        if !self.shutting_down {
            return false;
        }
        if self.session.is_none() {
            self.clean_shutdown = true;
            return true;
        }
        if let Some(dl) = self.shutdown_deadline {
            if Instant::now() >= dl {
                self.log(
                    "WARN",
                    "shutdown grace expired; forcing session termination",
                );
                self.force_kill_session();
                self.clean_shutdown = true;
                return true;
            }
        }
        false
    }

    fn handle_client(&mut self, mut stream: UnixStream) -> bool {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        let mut line = String::new();
        {
            let mut reader = BufReader::new(&mut stream);
            if let Err(e) = reader.read_line(&mut line) {
                let resp = ControlResponse::error(format!("read request: {e}"));
                let serialized = serde_json::to_string(&resp).unwrap_or_default();
                let _ = stream.write_all(format!("{serialized}\n").as_bytes());
                return false;
            }
        }
        let req: Result<ControlRequest, _> = serde_json::from_str(line.trim());
        let mut shutdown_after = false;
        let resp = match req {
            Ok(ControlRequest::Ping) => ControlResponse::message("pong"),
            Ok(ControlRequest::Status) => ControlResponse::status(self.status_report()),
            Ok(ControlRequest::Shutdown) => {
                shutdown_after = true;
                ControlResponse::message("shutting down")
            }
            Ok(ControlRequest::Install { apk_path }) => self.handle_install(&apk_path),
            Ok(ControlRequest::Launch { package, activity }) => {
                self.handle_launch(&package, activity.as_deref())
            }
            Ok(ControlRequest::Uninstall { package, keep_data }) => {
                self.handle_uninstall(&package, keep_data)
            }
            Ok(ControlRequest::ListApps) => self.handle_list_apps(false),
            Ok(ControlRequest::ListUserApps) => self.handle_list_apps(true),
            Ok(ControlRequest::GsfId) => self.handle_gsf_id(),
            Err(e) => ControlResponse::error(format!("invalid request: {e}")),
        };
        if !shutdown_after {
            self.schedule_idle_shutdown();
        }
        if let Ok(mut s) = serde_json::to_string(&resp) {
            s.push('\n');
            let _ = stream.write_all(s.as_bytes());
            let _ = stream.flush();
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
        shutdown_after
    }

    fn run(&mut self) -> i32 {
        self.log(
            "INFO",
            &format!(
                "starting droidlayerd pid={} config={} bundle={}",
                std::process::id(),
                self.cfg.config_path.display(),
                self.cfg.bundle_dir.display()
            ),
        );
        self.clean_staging_root();
        network::clear_published(&self.layout.network_dir());
        if self.cfg.daemon.android_on_demand {
            self.session_desired = false;
            self.session_state = "idle".into();
            self.log(
                "INFO",
                "Android session is demand-driven; waiting for a control request",
            );
            self.write_state();
        } else {
            self.session_desired = true;
            self.refresh_host_network();
            self.ensure_gpu_daemon();
            self.ensure_audio_bridge();
            self.start_session();
        }
        loop {
            if STOP_REQUESTED.load(Ordering::Relaxed) {
                self.begin_shutdown();
            }
            loop {
                match self.listener.accept() {
                    Ok((stream, _)) => {
                        if self.handle_client(stream) {
                            self.begin_shutdown();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(e) => {
                        self.log("WARN", &format!("accept: {e}"));
                        break;
                    }
                }
            }
            let session_fd = self.session.as_ref().map(|s| s.stream.as_raw_fd());
            if let Some(fd) = session_fd {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let pr = unsafe { libc::poll(&mut pfd, 1, 0) };
                if pr > 0 {
                    self.drain_session_events();
                }
            }
            self.reap_session();
            self.drain_controller();
            self.reap_presenter();
            self.reap_gpu_daemon();
            if !self.shutting_down && (self.session.is_some() || self.session_desired) {
                self.ensure_gpu_daemon();
                self.ensure_audio_bridge();
                if self
                    .network_retry_at
                    .map(|t| Instant::now() >= t)
                    .unwrap_or(true)
                {
                    self.refresh_host_network();
                }
            }
            self.maybe_idle_shutdown();

            if !self.shutting_down {
                if self.session.is_none() {
                    if let Some(at) = self.session_restart_at {
                        if Instant::now() >= at {
                            self.session_restart_at = None;
                            self.start_session();
                        }
                    }
                }
                let ready = self.session.as_ref().map(|s| s.ready).unwrap_or(false);
                if ready {
                    for i in 0..self.tasks.len() {
                        let due = self.tasks[i].state == "restarting"
                            && self.tasks[i]
                                .restart_at
                                .map(|t| Instant::now() >= t)
                                .unwrap_or(false);
                        if due {
                            self.send_spawn(i);
                        }
                    }
                }
            }

            if self.maybe_finish_shutdown() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.stop_audio_bridge("daemon exit");
        self.stop_gpu_daemon("daemon exit");
        self.clean_shutdown = true;
        self.write_state();
        let pid_path = self.layout.pid_path();
        let sock_path = self.layout.socket_path();
        let _ = fs::remove_file(&sock_path);
        let _ = fs::remove_file(&pid_path);
        self.log("INFO", "shutdown complete (clean)");
        0
    }
}

fn usage() -> ! {
    eprintln!("usage: droidlayerd [--config PATH]");
    eprintln!("  Runs the Android runtime host daemon in the foreground.");
    eprintln!(
        "  Default config: XDG_CONFIG_HOME/droidlayer/config.toml (or ~/.config/droidlayer/config.toml)"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => usage(),
            "--version" => {
                println!("droidlayerd {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--config" | "-c" => {
                i += 1;
                if i >= args.len() {
                    usage();
                }
                config_path = Some(PathBuf::from(&args[i]));
            }
            other => {
                eprintln!("droidlayerd: unknown argument {other}");
                usage();
            }
        }
        i += 1;
    }
    let config_path = config_path.unwrap_or_else(config::default_config_path);
    let cfg = match ResolvedConfig::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("droidlayerd: {e}");
            std::process::exit(2);
        }
    };
    let layout = RuntimeLayout::from_config(&cfg);
    if let Err(e) = layout.ensure() {
        eprintln!("droidlayerd: {e}");
        std::process::exit(2);
    }
    let bundle = match Bundle::load(&cfg.bundle_dir) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("droidlayerd: {e}");
            std::process::exit(2);
        }
    };
    let sandbox_bin = match find_sandbox_bin() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("droidlayerd: {e}");
            std::process::exit(2);
        }
    };
    let _lock = match InstanceLock::acquire(&layout.run_dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("droidlayerd: {e}");
            std::process::exit(1);
        }
    };
    let spec = match idmap::build_sandbox_spec(&cfg, &bundle) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("droidlayerd: {e}");
            std::process::exit(2);
        }
    };
    let logger = match Logger::open(&layout.daemon_log()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("droidlayerd: {e}");
            std::process::exit(2);
        }
    };
    let wm_dir = layout.data_dir.join(".droidlayer-wm");
    if let Err(e) = fs::create_dir_all(&wm_dir) {
        eprintln!("droidlayerd: create wm dir: {e}");
        std::process::exit(2);
    }
    let _ = fs::set_permissions(&wm_dir, fs::Permissions::from_mode(0o777));
    if let Err(e) = portal::start(&wm_dir) {
        eprintln!("droidlayerd: start host file portal broker: {e}");
        std::process::exit(2);
    }
    if let Err(e) = clipboard::start(&wm_dir) {
        eprintln!("droidlayerd: start host clipboard broker: {e}");
        std::process::exit(2);
    }
    // The presenter rewrites this file for every launched window; never let a
    // previous session's window geometry leak into a fresh Android boot.
    let _ = fs::remove_file(
        layout
            .data_dir
            .join(".droidlayer-display")
            .join("display.cfg"),
    );
    let socket = layout.socket_path();
    let _ = fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("droidlayerd: bind {}: {e}", socket.display());
            std::process::exit(1);
        }
    };
    let _ = fs::set_permissions(&socket, fs::Permissions::from_mode(0o600));
    if let Err(e) = listener.set_nonblocking(true) {
        eprintln!("droidlayerd: set listener nonblocking: {e}");
        std::process::exit(1);
    }
    if let Err(e) = fs::write(layout.pid_path(), format!("{}\n", std::process::id())) {
        eprintln!("droidlayerd: write pid: {e}");
        std::process::exit(1);
    }
    install_signal_handlers();
    let tasks = cfg.tasks.iter().cloned().map(TaskRuntime::new).collect();
    let network_dir = layout.network_dir();
    let on_demand = cfg.daemon.android_on_demand;
    let mut daemon = Daemon {
        cfg,
        layout,
        sandbox_bin,
        logger,
        _lock,
        listener,
        started_at_ms: now_ms(),
        session: None,
        session_state: if on_demand {
            "idle".into()
        } else {
            "starting".into()
        },
        session_desired: !on_demand,
        idle_deadline: None,
        stopping_for_idle: false,
        idle_stop_deadline: None,
        last_landlock_abi: None,
        session_restarts: 0,
        session_restart_at: None,
        session_backoff_ms: 500,
        session_error: None,
        tasks,
        pending_ops: HashMap::new(),
        presenters: HashMap::new(),
        controller: None,
        controller_retry_at: None,
        launch_results: HashMap::new(),
        pending_guest_apps: Vec::new(),
        gpu_daemon: None,
        allocator_daemon: None,
        audio_bridge: None,
        gpu_retry_at: None,
        allocator_retry_at: None,
        audio_retry_at: None,
        next_op_seq: 0,
        shutting_down: false,
        shutdown_deadline: None,
        clean_shutdown: false,
        network_publisher: HostNetworkPublisher::new(network_dir),
        network_retry_at: None,
        spec,
    };
    let code = daemon.run();
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_package_names() {
        assert!(Daemon::validate_package_name("com.example.droidlayertest").is_ok());
        assert!(Daemon::validate_package_name("a.b_c._d1").is_ok());
        for bad in [
            "",
            "com..app",
            ".com.app",
            "com.app.",
            "1com.app",
            "com.ex-app",
        ] {
            assert!(
                Daemon::validate_package_name(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn composes_activity_components() {
        assert_eq!(
            Daemon::compose_component("com.example.app", None).unwrap(),
            None
        );
        assert_eq!(
            Daemon::compose_component("com.example.app", Some(".MainActivity"))
                .unwrap()
                .as_deref(),
            Some("com.example.app/.MainActivity")
        );
        assert_eq!(
            Daemon::compose_component("com.example.app", Some("MainActivity"))
                .unwrap()
                .as_deref(),
            Some("com.example.app/.MainActivity")
        );
        assert_eq!(
            Daemon::compose_component("com.example.app", Some("com.example.app.Other"))
                .unwrap()
                .as_deref(),
            Some("com.example.app/com.example.app.Other")
        );
        assert_eq!(
            Daemon::compose_component("com.example.app", Some("com.example.app/.Other"))
                .unwrap()
                .as_deref(),
            Some("com.example.app/.Other")
        );
        for bad in ["", ".", "/", "com.example.app/", "../Main", "a b"] {
            assert!(
                Daemon::compose_component("com.example.app", Some(bad)).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn summarizes_last_nonempty_output_line() {
        assert_eq!(Daemon::summarize_output("one\n  two  \n\n"), "two");
        assert_eq!(Daemon::summarize_output(""), "");
        let long = "x".repeat(305);
        let summary = Daemon::summarize_output(&long);
        assert_eq!(summary.len(), 303);
        assert!(summary.ends_with("..."));
    }
}
