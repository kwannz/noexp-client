//! 职责：执行受管命令并管理交互终端会话。
//! 边界与依赖：复用沙箱、统一进程边界与公共终端契约。
//! 核心不变量：所有派生先授权，未保留的会话必须在释放时结束。
//! Managed local terminal execution driver (`crates/drivers/src/terminal/mod.rs`).
//!
//! Enforces Rule 2 (subprocess spawning confined to `crates/drivers`), binds execution to
//! the requested project/worktree `cwd`, streams stdout/stderr chunks in real time, bounds
//! captured output against runaway commands, and guarantees `< 1s` forced cancellation via
//! `exec_id` registry + whole-tree termination in `crate::process`.

mod interactive;
pub mod sandbox;
pub use interactive::DetachedSessionRegistry;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, ErrorClass, TerminalExecRequest, TerminalExecResult, TerminalSandboxPolicy,
};

use crate::process::{CapturedStream, ChunkSink, ProcessError, RunLimits};

pub use sandbox::{build_macos_sandbox_profile, probe_sandbox_availability, spawn_sandboxed};

type StreamChunkCallback = Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>;

/// Default command timeout when `req.timeout_secs` is omitted.
pub const DEFAULT_TERMINAL_TIMEOUT_SECS: u64 = 120;
/// Upper bound for caller-requested timeout seconds.
pub const MAX_TERMINAL_TIMEOUT_SECS: u64 = 1_800;
/// Hard per-stream in-memory capture limit to protect the host against runaway output.
pub const DEFAULT_MAX_CAPTURE_BYTES: usize = 512 * 1024;

/// Cross-platform shell launcher resolution (Unix `sh -c`, Windows `cmd.exe /C`).
pub fn resolve_shell_invocation(command: &str, is_windows: bool) -> (String, Vec<String>) {
    if is_windows {
        let comspec = std::env::var("COMSPEC")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "cmd.exe".to_string());
        (comspec, vec!["/C".to_string(), command.to_string()])
    } else {
        let shell = if Path::new("/bin/sh").is_file() {
            "/bin/sh".to_string()
        } else {
            "sh".to_string()
        };
        (shell, vec!["-c".to_string(), command.to_string()])
    }
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\` / `\\?\UNC\`).
pub fn strip_verbatim_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(unc) = trimmed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        trimmed.to_string()
    }
}

struct ActiveExecGuard {
    active: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    exec_id: String,
}

impl Drop for ActiveExecGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.active.lock() {
            map.remove(&self.exec_id);
        }
    }
}

#[derive(Debug, Clone)]
pub struct ManagedTerminal {
    active: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    sessions: Arc<DetachedSessionRegistry>,
    default_timeout: Duration,
    max_capture_bytes: usize,
    data_dir: Option<PathBuf>,
}

impl Default for ManagedTerminal {
    fn default() -> Self {
        Self::new()
    }
}

impl ManagedTerminal {
    pub fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(HashMap::new())),
            sessions: Arc::new(DetachedSessionRegistry::default()),
            default_timeout: Duration::from_secs(DEFAULT_TERMINAL_TIMEOUT_SECS),
            max_capture_bytes: DEFAULT_MAX_CAPTURE_BYTES,
            data_dir: None,
        }
    }

    pub fn with_data_dir(data_dir: PathBuf) -> Self {
        Self {
            data_dir: Some(data_dir),
            ..Self::new()
        }
    }

    pub fn with_limits(default_timeout: Duration, max_capture_bytes: usize) -> Self {
        Self {
            active: Arc::new(Mutex::new(HashMap::new())),
            sessions: Arc::new(DetachedSessionRegistry::default()),
            default_timeout,
            max_capture_bytes: max_capture_bytes.max(1024),
            data_dir: None,
        }
    }

    /// Signals cancellation for a running `exec_id`. Returns `true` if the execution was active.
    pub fn cancel(&self, exec_id: &str) -> bool {
        let clean = exec_id.trim();
        if clean.is_empty() {
            return false;
        }
        if self
            .pty_sessions()
            .iter()
            .any(|session| session.exec_id == clean)
        {
            return match self.signal_pty(clean, kernel::TerminalSignal::Kill) {
                Ok(()) => true,
                Err(error) => {
                    tracing::error!(%error, exec_id = clean, "Failed cancelling interactive terminal");
                    false
                }
            };
        }
        let guard = match self.active.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(tx) = guard.get(clean) {
            let _sent = tx.send(true);
            return true;
        }
        false
    }

    /// Returns the number of currently active terminal commands (for diagnostics & tests).
    // integration-test-hook: crates/drivers/tests/workspace_host_tests.rs
    pub fn active_count(&self) -> usize {
        match self.active.lock() {
            Ok(g) => g.len(),
            Err(poisoned) => poisoned.into_inner().len(),
        }
    }

    /// Executes a shell command bound to `req.cwd` under default workspace sandbox policy.
    pub async fn exec(
        &self,
        req: &TerminalExecRequest,
        on_chunk: Option<StreamChunkCallback>,
    ) -> AppResult<TerminalExecResult> {
        let cwd = resolve_working_dir(req.cwd.as_deref())?;
        let policy = TerminalSandboxPolicy::for_workspace(Some(cwd), self.data_dir.clone(), false);
        self.exec_with_policy(req, &policy, on_chunk).await
    }

    /// Executes a shell command bound to `req.cwd` via the single `spawn_sandboxed` entrypoint,
    /// applying the caller's `TerminalSandboxPolicy` and emitting streaming chunks via `on_chunk`.
    pub async fn exec_with_policy(
        &self,
        req: &TerminalExecRequest,
        policy: &TerminalSandboxPolicy,
        on_chunk: Option<StreamChunkCallback>,
    ) -> AppResult<TerminalExecResult> {
        let command_text = req.command.trim();
        if command_text.is_empty() {
            return Err(AppError::InvalidInput(
                "Terminal command cannot be empty".to_string(),
            ));
        }

        let cwd = resolve_working_dir(req.cwd.as_deref())?;
        let cwd_display = strip_verbatim_prefix(&cwd.to_string_lossy());
        let exec_id = req
            .exec_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let timeout = match req.timeout_secs {
            Some(secs) => Duration::from_secs(u64::from(secs).clamp(1, MAX_TERMINAL_TIMEOUT_SECS)),
            None => self.default_timeout,
        };

        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut map = match self.active.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.insert(exec_id.clone(), cancel_tx);
        }
        let _guard = ActiveExecGuard {
            active: Arc::clone(&self.active),
            exec_id: exec_id.clone(),
        };

        let (shell_bin, shell_args) = resolve_shell_invocation(command_text, cfg!(windows));
        let started = Instant::now();

        let mut spawned = spawn_sandboxed(
            &shell_bin,
            &shell_args,
            &cwd,
            policy,
            self.data_dir.as_deref(),
        )?;
        let sandboxed = spawned.sandboxed;
        let sink: Option<ChunkSink> = on_chunk.map(|cb| -> ChunkSink {
            Arc::new(move |stream: &'static str, bytes: &[u8]| {
                cb(stream, &String::from_utf8_lossy(bytes));
            })
        });
        let limits = RunLimits::new(Some(timeout))
            .cancel_on(Some(cancel_rx))
            .max_output_bytes(self.max_capture_bytes)
            .on_chunk(sink);

        let output = match spawned.child.collect(limits).await {
            Ok(output) => output,
            Err(ProcessError::Cancelled { .. }) => {
                tracing::info!(
                    module = "TRM",
                    code = "TRM-003",
                    exec_id = %exec_id,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    "Cancelled running terminal command"
                );
                return Err(AppError::Cancelled(format!(
                    "Terminal command cancelled (exec_id={exec_id})"
                )));
            }
            Err(ProcessError::TimedOut { .. }) => {
                tracing::warn!(
                    module = "TRM",
                    code = "TRM-002",
                    exec_id = %exec_id,
                    timeout_secs = timeout.as_secs(),
                    "Terminal command timed out"
                );
                return Err(AppError::coded(
                    "TRM-002",
                    ErrorClass::Transient,
                    format!(
                        "Terminal command timed out after {}s (exec_id={exec_id})",
                        timeout.as_secs()
                    ),
                ));
            }
            Err(err) => {
                return Err(AppError::coded(
                    "TRM-004",
                    ErrorClass::Transient,
                    format!("Failed waiting for terminal command (exec_id={exec_id}): {err}"),
                ));
            }
        };
        let status = output.status;
        let stdout = captured_text(&output.stdout, self.max_capture_bytes);
        let raw_stderr = captured_text(&output.stderr, self.max_capture_bytes);
        let duration_ms = match u32::try_from(started.elapsed().as_millis()) {
            Ok(ms) => ms,
            Err(_) => u32::MAX,
        };
        let exit_code = match status.code() {
            Some(code) => code,
            None => -1,
        };
        let stderr =
            if sandboxed && exit_code != 0 && sandbox::looks_like_sandbox_denial(&raw_stderr) {
                sandbox::annotate_sandbox_boundary_stderr(raw_stderr)
            } else {
                raw_stderr
            };

        Ok(TerminalExecResult {
            exec_id,
            cwd: cwd_display,
            command: command_text.to_string(),
            exit_code,
            stdout,
            stderr,
            stored_output_id: None,
            duration_ms,
        })
    }
}

fn resolve_working_dir(raw_cwd: Option<&str>) -> AppResult<PathBuf> {
    let cleaned = raw_cwd.map(strip_verbatim_prefix).filter(|s| !s.is_empty());
    let path = match cleaned {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir().map_err(|err| {
            AppError::coded(
                "TRM-005",
                ErrorClass::UserFixable,
                format!("Failed to resolve current working directory: {err}"),
            )
        })?,
    };
    if !path.exists() || !path.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Terminal cwd does not exist or is not a directory: {}",
            path.display()
        )));
    }
    Ok(path)
}

/// Captured text with a visible marker when the stream went over the capture cap.
fn captured_text(stream: &CapturedStream, max_capture_bytes: usize) -> String {
    let mut text = String::from_utf8_lossy(&stream.bytes).into_owned();
    if stream.truncated {
        text.push_str(&format!(
            "\n...[output truncated at {} bytes; total_bytes={}]",
            max_capture_bytes, stream.total_bytes
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_shell_invocation_matches_unix_and_windows() {
        let (bin_unix, args_unix) = resolve_shell_invocation("echo hi", false);
        assert!(bin_unix.ends_with("sh"));
        assert_eq!(args_unix, vec!["-c".to_string(), "echo hi".to_string()]);

        let (bin_win, args_win) = resolve_shell_invocation("echo hi", true);
        assert!(!bin_win.is_empty());
        assert_eq!(args_win, vec!["/C".to_string(), "echo hi".to_string()]);
    }

    #[test]
    fn strip_verbatim_prefix_handles_standard_and_unc_paths() {
        assert_eq!(
            strip_verbatim_prefix(r"\\?\C:\Users\dev\repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(strip_verbatim_prefix("/tmp/repo"), "/tmp/repo");
    }
}
