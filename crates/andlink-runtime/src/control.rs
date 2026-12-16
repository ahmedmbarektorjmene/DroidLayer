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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<StatusReport>,
}

impl ControlResponse {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            message: None,
            status: None,
        }
    }
    pub fn message(msg: impl Into<String>) -> Self {
        Self {
            ok: true,
            error: None,
            message: Some(msg.into()),
            status: None,
        }
    }
    pub fn status(status: StatusReport) -> Self {
        Self {
            ok: true,
            error: None,
            message: None,
            status: Some(status),
        }
    }
    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
            message: None,
            status: None,
        }
    }
}

pub fn send_request(
    layout: &RuntimeLayout,
    request: &ControlRequest,
) -> Result<ControlResponse, String> {
    let path = layout.socket_path();
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("connect {}: {e} (is andlinkd running?)", path.display()))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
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
        let err = ControlResponse::error("boom");
        let text = serde_json::to_string(&err).unwrap();
        assert!(text.contains("\"ok\":false"));
        assert!(text.contains("\"error\":\"boom\""));
    }
}
