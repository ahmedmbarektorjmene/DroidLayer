use andlink_runtime::bundle::Bundle;
use andlink_runtime::config::{self, Profile, ResolvedConfig, RestartPolicy, TaskConfig};
use andlink_runtime::control::{
    ControlRequest, ControlResponse, DaemonStatus, ExitReport, SessionStatus, StatusReport,
    TaskStatusReport,
};
use andlink_runtime::idmap;
use andlink_runtime::layout::{InstanceLock, RuntimeLayout};
use andlink_sandbox::{SandboxSpec, SessionCommand, SessionEvent, TaskProfile, TaskSpec};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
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
        let line = format!("[andlinkd {}] {} {}\n", ms, level, msg);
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
    last_landlock_abi: Option<i64>,
    session_restarts: u32,
    session_restart_at: Option<Instant>,
    session_backoff_ms: u64,
    session_error: Option<String>,
    tasks: Vec<TaskRuntime>,
    shutting_down: bool,
    shutdown_deadline: Option<Instant>,
    clean_shutdown: bool,
    spec: SandboxSpec,
}

fn find_sandbox_bin() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("ANDLINK_SANDBOX_BIN") {
        let p = PathBuf::from(p);
        let md =
            fs::metadata(&p).map_err(|e| format!("ANDLINK_SANDBOX_BIN {}: {e}", p.display()))?;
        if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
            return Err(format!(
                "ANDLINK_SANDBOX_BIN {} is not executable",
                p.display()
            ));
        }
        return Ok(p);
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    let candidate = dir.join("andlink-sandbox");
    let md = fs::metadata(&candidate).map_err(|e| {
        format!(
            "cannot find sandbox helper {} ({e}); build the workspace or set ANDLINK_SANDBOX_BIN",
            candidate.display()
        )
    })?;
    if !md.is_file() || md.permissions().mode() & 0o111 == 0 {
        return Err(format!("{} is not executable", candidate.display()));
    }
    Ok(candidate)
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
                "[andlinkd {}] starting Android session via {}\n",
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
                }
            }
            SessionEvent::Pong => {}
            SessionEvent::Spawned { id, pid } => {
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
            self.session_state = if self.shutting_down {
                "stopped".into()
            } else {
                "exited".into()
            };
            if self.shutting_down {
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
            } else {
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
            }
            self.write_state();
        }
    }

    fn begin_shutdown(&mut self) {
        if self.shutting_down {
            return;
        }
        self.shutting_down = true;
        self.clean_shutdown = false;
        self.log("INFO", "shutdown requested");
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
            Err(e) => ControlResponse::error(format!("invalid request: {e}")),
        };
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
                "starting andlinkd pid={} config={} bundle={}",
                std::process::id(),
                self.cfg.config_path.display(),
                self.cfg.bundle_dir.display()
            ),
        );
        self.start_session();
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
    eprintln!("usage: andlinkd [--config PATH]");
    eprintln!("  Runs the Android runtime host daemon in the foreground.");
    eprintln!(
        "  Default config: XDG_CONFIG_HOME/andlink/config.toml (or ~/.config/andlink/config.toml)"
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
                println!("andlinkd {}", env!("CARGO_PKG_VERSION"));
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
                eprintln!("andlinkd: unknown argument {other}");
                usage();
            }
        }
        i += 1;
    }
    let config_path = config_path.unwrap_or_else(config::default_config_path);
    let cfg = match ResolvedConfig::load(&config_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("andlinkd: {e}");
            std::process::exit(2);
        }
    };
    let layout = RuntimeLayout::from_config(&cfg);
    if let Err(e) = layout.ensure() {
        eprintln!("andlinkd: {e}");
        std::process::exit(2);
    }
    let bundle = match Bundle::load(&cfg.bundle_dir) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("andlinkd: {e}");
            std::process::exit(2);
        }
    };
    let sandbox_bin = match find_sandbox_bin() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("andlinkd: {e}");
            std::process::exit(2);
        }
    };
    let _lock = match InstanceLock::acquire(&layout.run_dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("andlinkd: {e}");
            std::process::exit(1);
        }
    };
    let spec = match idmap::build_sandbox_spec(&cfg, &bundle) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("andlinkd: {e}");
            std::process::exit(2);
        }
    };
    let logger = match Logger::open(&layout.daemon_log()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("andlinkd: {e}");
            std::process::exit(2);
        }
    };
    let socket = layout.socket_path();
    let _ = fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("andlinkd: bind {}: {e}", socket.display());
            std::process::exit(1);
        }
    };
    let _ = fs::set_permissions(&socket, fs::Permissions::from_mode(0o600));
    if let Err(e) = listener.set_nonblocking(true) {
        eprintln!("andlinkd: set listener nonblocking: {e}");
        std::process::exit(1);
    }
    if let Err(e) = fs::write(layout.pid_path(), format!("{}\n", std::process::id())) {
        eprintln!("andlinkd: write pid: {e}");
        std::process::exit(1);
    }
    install_signal_handlers();
    let tasks = cfg.tasks.iter().cloned().map(TaskRuntime::new).collect();
    let mut daemon = Daemon {
        cfg,
        layout,
        sandbox_bin,
        logger,
        _lock,
        listener,
        started_at_ms: now_ms(),
        session: None,
        session_state: "starting".into(),
        last_landlock_abi: None,
        session_restarts: 0,
        session_restart_at: None,
        session_backoff_ms: 500,
        session_error: None,
        tasks,
        shutting_down: false,
        shutdown_deadline: None,
        clean_shutdown: false,
        spec,
    };
    let code = daemon.run();
    std::process::exit(code);
}
