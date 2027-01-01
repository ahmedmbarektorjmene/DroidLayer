use crate::layout::RuntimeLayout;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ControlRequest {
    Ping,
    Status,
    Shutdown,
    /// Install a host APK into the running Android session through the
    /// genuine PackageManager/installd pipeline.
    Install {
        apk_path: String,
    },
    /// Launch an installed package through ActivityManager/Zygote. When
    /// activity is omitted the package's launcher activity is resolved by
    /// PackageManager.
    Launch {
        package: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activity: Option<String>,
    },
    /// Uninstall a package through PackageManager and remove its host desktop
    /// shortcut.
    Uninstall {
        package: String,
        #[serde(default)]
        keep_data: bool,
    },
    /// List installed packages in the running Android session.
    ListApps,
    /// List installed third-party (non-system) packages for the GUI.
    ListUserApps,
    /// Read the Google Services Framework ID (GSF ID) from the running
    /// Android session for Play Protect device registration.
    GsfId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExitReport {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStatusReport {
    pub id: String,
    pub profile: String,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub state: String,
    pub pid: Option<i32>,
    pub last_exit: Option<ExitReport>,
    pub restarts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStatus {
    pub state: String,
    pub pid: Option<u32>,
    pub restarts: u32,
    pub binderfs: bool,
    pub landlock_abi: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub pid: u32,
    pub started_at_ms: u128,
    pub config_path: String,
    pub bundle_dir: String,
    pub data_dir: String,
    pub logs_dir: String,
    pub run_dir: String,
    pub clean_shutdown: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusReport {
    pub daemon: DaemonStatus,
    pub session: SessionStatus,
    pub tasks: Vec<TaskStatusReport>,
}

/// Result of a one-shot runtime operation (install or launch).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationResult {
    pub action: String,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<StatusReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<OperationResult>,
}

impl ControlResponse {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            message: None,
            status: None,
            result: None,
        }
    }
    pub fn message(msg: impl Into<String>) -> Self {
        Self {
            ok: true,
            error: None,
            message: Some(msg.into()),
            status: None,
            result: None,
        }
    }
    pub fn status(status: StatusReport) -> Self {
        Self {
            ok: true,
            error: None,
            message: None,
            status: Some(status),
            result: None,
        }
    }
    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
            message: None,
            status: None,
            result: None,
        }
    }
    pub fn operation(result: OperationResult) -> Self {
        Self {
            ok: true,
            error: None,
            message: None,
            status: None,
            result: Some(result),
        }
    }
    pub fn failed_operation(msg: impl Into<String>, result: OperationResult) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
            message: None,
            status: None,
            result: Some(result),
        }
    }
}

pub fn send_request(
    layout: &RuntimeLayout,
    request: &ControlRequest,
) -> Result<ControlResponse, String> {
    let path = layout.socket_path();
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("connect {}: {e} (is droidlayerd running?)", path.display()))?;
    // One-shot install/launch requests wait for the Android task to finish.
    let read_timeout = match request {
        ControlRequest::Install { .. } => Duration::from_secs(150),
        ControlRequest::Launch { .. } => Duration::from_secs(90),
        ControlRequest::Uninstall { .. } => Duration::from_secs(90),
        ControlRequest::ListApps | ControlRequest::ListUserApps | ControlRequest::GsfId => {
            Duration::from_secs(60)
        }
        _ => Duration::from_secs(5),
    };
    stream
        .set_read_timeout(Some(read_timeout))
        .map_err(|e| format!("set read timeout: {e}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| format!("set write timeout: {e}"))?;
    let mut line = serde_json::to_vec(request).map_err(|e| format!("encode request: {e}"))?;
    line.push(b'\n');
    stream
        .write_all(&line)
        .map_err(|e| format!("write request: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader
        .read_line(&mut resp)
        .map_err(|e| format!("read response: {e}"))?;
    if resp.trim().is_empty() {
        return Err("daemon closed connection without a response".into());
    }
    serde_json::from_str(&resp).map_err(|e| format!("decode response: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_requests_use_stable_tagged_encoding() {
        assert_eq!(
            serde_json::to_string(&ControlRequest::Ping).unwrap(),
            r#"{"cmd":"ping"}"#
        );
        assert_eq!(
            serde_json::to_string(&ControlRequest::Shutdown).unwrap(),
            r#"{"cmd":"shutdown"}"#
        );
        let status: ControlRequest = serde_json::from_str(r#"{"cmd":"status"}"#).unwrap();
        assert!(matches!(status, ControlRequest::Status));
        assert_eq!(
            serde_json::to_string(&ControlRequest::Install {
                apk_path: "/tmp/app.apk".into()
            })
            .unwrap(),
            r#"{"cmd":"install","apk_path":"/tmp/app.apk"}"#
        );
        assert_eq!(
            serde_json::to_string(&ControlRequest::Launch {
                package: "com.example.app".into(),
                activity: None
            })
            .unwrap(),
            r#"{"cmd":"launch","package":"com.example.app"}"#
        );
        assert_eq!(
            serde_json::to_string(&ControlRequest::Uninstall {
                package: "com.example.app".into(),
                keep_data: false,
            })
            .unwrap(),
            r#"{"cmd":"uninstall","package":"com.example.app","keep_data":false}"#
        );
        let launch: ControlRequest = serde_json::from_str(
            r#"{"cmd":"launch","package":"com.example.app","activity":".MainActivity"}"#,
        )
        .unwrap();
        assert!(matches!(
            launch,
            ControlRequest::Launch {
                activity: Some(_),
                ..
            }
        ));
        assert_eq!(
            serde_json::to_string(&ControlRequest::GsfId).unwrap(),
            r#"{"cmd":"gsf_id"}"#
        );
        assert!(serde_json::from_str::<ControlRequest>(r#"{"cmd":"bogus"}"#).is_err());
    }

    #[test]
    fn response_omits_absent_fields_and_roundtrips_status() {
        let ok = ControlResponse::message("pong");
        let json = serde_json::to_string(&ok).unwrap();
        assert!(json.contains("\"ok\":true"));
        assert!(json.contains("\"message\":\"pong\""));
        assert!(!json.contains("error"));
        assert!(!json.contains("status"));

        let status = StatusReport {
            daemon: DaemonStatus {
                pid: 42,
                started_at_ms: 100,
                config_path: "/tmp/config.toml".into(),
                bundle_dir: "/tmp/bundle".into(),
                data_dir: "/tmp/data".into(),
                logs_dir: "/tmp/logs".into(),
                run_dir: "/tmp/run".into(),
                clean_shutdown: false,
            },
            session: SessionStatus {
                state: "running".into(),
                pid: Some(43),
                restarts: 0,
                binderfs: true,
                landlock_abi: Some(6),
            },
            tasks: vec![TaskStatusReport {
                id: "app".into(),
                profile: "app".into(),
                uid: Some(10000),
                gid: Some(10000),
                state: "running".into(),
                pid: Some(2),
                last_exit: None,
                restarts: 0,
            }],
        };
        let resp = ControlResponse::status(status);
        let text = serde_json::to_string(&resp).unwrap();
        let decoded: ControlResponse = serde_json::from_str(&text).unwrap();
        assert!(decoded.ok);
        assert_eq!(decoded.status.unwrap().tasks[0].id, "app");
        let op = ControlResponse::operation(OperationResult {
            action: "install".into(),
            exit_code: Some(0),
            signal: None,
            output: "Success\n".into(),
        });
        let text = serde_json::to_string(&op).unwrap();
        let decoded: ControlResponse = serde_json::from_str(&text).unwrap();
        assert_eq!(decoded.result.unwrap().output, "Success\n");
        let failed = ControlResponse::failed_operation(
            "install failed",
            OperationResult {
                action: "install".into(),
                exit_code: Some(1),
                signal: None,
                output: "Failure\n".into(),
            },
        );
        assert!(!failed.ok);
        assert_eq!(failed.result.unwrap().exit_code, Some(1));
        let err = ControlResponse::error("boom");
        let text = serde_json::to_string(&err).unwrap();
        assert!(text.contains("\"ok\":false"));
        assert!(text.contains("\"error\":\"boom\""));
    }
}
