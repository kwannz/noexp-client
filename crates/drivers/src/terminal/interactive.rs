//! 职责：管理真实 PTY 输入、尺寸、输出与经审批保留的后台会话。
//! 边界与依赖：复用终端沙箱与 process.rs 派生入口，不绕过上层审批。
//! 核心不变量：未保留会话随调用者释放而终止；注册表释放时终止全部会话。

use super::{
    resolve_shell_invocation, resolve_working_dir, sandbox, ManagedTerminal, StreamChunkCallback,
    DEFAULT_MAX_CAPTURE_BYTES, MAX_TERMINAL_TIMEOUT_SECS,
};
use crate::process::{self, pty::PtyControl};
use kernel::{
    AppError, AppResult, TerminalExecRequest, TerminalExecResult, TerminalSandboxPolicy,
    TerminalSessionInfo, TerminalSignal, TerminalSize,
};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

struct Session {
    info: TerminalSessionInfo,
    control: PtyControl,
    input: std::sync::mpsc::SyncSender<(String, oneshot::Sender<AppResult<()>>)>,
}

#[derive(Default)]
pub struct DetachedSessionRegistry {
    sessions: Mutex<HashMap<String, Session>>,
}

impl std::fmt::Debug for DetachedSessionRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DetachedSessionRegistry")
            .field("active", &lock(&self.sessions).len())
            .finish()
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl DetachedSessionRegistry {
    fn with_session<T>(
        &self,
        id: &str,
        f: impl FnOnce(&mut Session) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut sessions = lock(&self.sessions);
        f(sessions.get_mut(id).ok_or_else(|| {
            AppError::InvalidInput("Interactive terminal is no longer running".into())
        })?)
    }

    fn finish(&self, id: &str) {
        lock(&self.sessions).remove(id);
    }
}

struct ExecutionOwner {
    registry: Arc<DetachedSessionRegistry>,
    id: String,
}
impl Drop for ExecutionOwner {
    fn drop(&mut self) {
        let mut sessions = lock(&self.registry.sessions);
        if sessions
            .get(&self.id)
            .is_some_and(|session| !session.info.detached)
        {
            sessions.remove(&self.id);
        }
    }
}

impl ManagedTerminal {
    pub fn pty_sessions(&self) -> Vec<TerminalSessionInfo> {
        let mut list: Vec<_> = lock(&self.sessions.sessions)
            .values()
            .map(|session| session.info.clone())
            .collect();
        list.sort_by(|a, b| a.exec_id.cmp(&b.exec_id));
        list
    }

    pub async fn write_pty(&self, id: &str, input: &str) -> AppResult<()> {
        if input.len() > 65536 {
            return Err(AppError::InvalidInput(
                "Terminal input exceeds 64 KiB".into(),
            ));
        }
        let sender = self
            .sessions
            .with_session(id, |session| Ok(session.input.clone()))?;
        let (tx, rx) = oneshot::channel();
        sender.try_send((input.into(), tx)).map_err(|error| {
            AppError::InvalidInput(format!("Terminal input queue unavailable: {error}"))
        })?;
        rx.await
            .map_err(|_| AppError::Internal("Terminal input worker stopped".into()))?
    }

    pub fn resize_pty(&self, id: &str, size: TerminalSize) -> AppResult<()> {
        self.sessions.with_session(id, |session| {
            session.control.resize(size)?;
            session.info.size = size;
            Ok(())
        })
    }

    /// Called only after AppContext's AskGate accepts the detach request.
    pub fn detach_pty(&self, id: &str) -> AppResult<TerminalSessionInfo> {
        self.sessions.with_session(id, |session| {
            session.info.detached = true;
            Ok(session.info.clone())
        })
    }

    pub fn signal_pty(&self, id: &str, signal: TerminalSignal) -> AppResult<()> {
        self.sessions
            .with_session(id, |session| session.control.signal(signal))
    }

    pub fn shutdown_pty(&self) {
        lock(&self.sessions.sessions).clear();
    }

    pub async fn exec_pty(
        &self,
        req: &TerminalExecRequest,
        policy: &TerminalSandboxPolicy,
        size: TerminalSize,
        on_chunk: Option<StreamChunkCallback>,
    ) -> AppResult<TerminalExecResult> {
        size.validate()?;
        if req.command.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Terminal command cannot be empty".into(),
            ));
        }
        let cwd = resolve_working_dir(req.cwd.as_deref())?;
        let id = req
            .exec_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let (shell, args) = resolve_shell_invocation(&req.command, cfg!(windows));
        let prepared = sandbox::prepare_terminal(&shell, &args, policy, self.data_dir.as_deref())?;
        let mut command = portable_pty::CommandBuilder::new(&prepared.program);
        command.args(&prepared.args);
        command.cwd(&cwd);
        command.env("TERM", "xterm-256color");
        if let Some(temp) = &prepared.temp_guard {
            command.env("TMPDIR", temp.path());
        }
        if policy.hook_active {
            command.env(kernel::env::HOOK_ACTIVE.name, "1");
        }
        let started = Instant::now();
        let spawned = {
            let mut sessions = lock(&self.sessions.sessions);
            if sessions.contains_key(&id) {
                return Err(AppError::InvalidInput(
                    "Terminal execution ID is already active".into(),
                ));
            }
            let spawned = process::spawn_pty(command, size)?;
            let (input, incoming) =
                std::sync::mpsc::sync_channel::<(String, oneshot::Sender<AppResult<()>>)>(16);
            let mut writer = spawned.writer;
            std::thread::spawn(move || {
                while let Ok((input, reply)) = incoming.recv() {
                    let outcome = writer
                        .write_all(input.as_bytes())
                        .and_then(|_| writer.flush())
                        .map_err(process::pty::io_error);
                    let failed = outcome.is_err();
                    let _delivered = reply.send(outcome);
                    if failed {
                        break;
                    }
                }
            });
            sessions.insert(
                id.clone(),
                Session {
                    info: TerminalSessionInfo {
                        exec_id: id.clone(),
                        conversation_id: req.conversation_id.clone(),
                        command: req.command.clone(),
                        cwd: cwd.to_string_lossy().into_owned(),
                        size,
                        detached: false,
                    },
                    control: spawned.control,
                    input,
                },
            );
            (spawned.reader, spawned.child)
        };
        let _owner = ExecutionOwner {
            registry: Arc::clone(&self.sessions),
            id: id.clone(),
        };
        let (tx, mut rx) = oneshot::channel();
        let registry = Arc::downgrade(&self.sessions);
        let worker_id = id.clone();
        let cap = self.max_capture_bytes.min(DEFAULT_MAX_CAPTURE_BYTES);
        tokio::task::spawn_blocking(move || {
            let (mut reader, mut child) = spawned;
            let capture = std::thread::spawn(move || -> AppResult<String> {
                let mut output = Vec::new();
                let mut buffer = [0u8; 8192];
                let mut truncated = false;
                let mut pending_text = Vec::new();
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            if let Some(sink) = &on_chunk {
                                pending_text.extend_from_slice(&buffer[..count]);
                                let ready = match std::str::from_utf8(&pending_text) {
                                    Ok(_) => pending_text.len(),
                                    Err(error) if error.error_len().is_none() => {
                                        error.valid_up_to()
                                    }
                                    Err(_) => pending_text.len(),
                                };
                                if ready > 0 {
                                    sink(
                                        "stdout",
                                        &String::from_utf8_lossy(&pending_text[..ready]),
                                    );
                                    pending_text.drain(..ready);
                                }
                            }
                            let remaining = cap.saturating_sub(output.len());
                            output.extend_from_slice(&buffer[..count.min(remaining)]);
                            truncated |= count > remaining;
                        }
                        Err(error) if error.raw_os_error() == Some(5) => break, // Unix PTY EOF.
                        Err(error) => return Err(process::pty::io_error(error)),
                    }
                }
                if !pending_text.is_empty() {
                    if let Some(sink) = &on_chunk {
                        sink("stdout", &String::from_utf8_lossy(&pending_text));
                    }
                }
                let mut text = String::from_utf8_lossy(&output).into_owned();
                if truncated {
                    text.push_str("\n...[terminal capture truncated]\n");
                }
                Ok(text)
            });
            let status = child.wait().map_err(process::pty::io_error);
            // Kill remaining descendants, close control handles, then drain the PTY reader.
            if let Some(registry) = registry.upgrade() {
                registry.finish(&worker_id);
            }
            let output = capture
                .join()
                .map_err(|_| AppError::Internal("Terminal reader panicked".into()))
                .and_then(|result| result);
            drop(prepared);
            let result = status.and_then(|status| {
                output.map(|text| (i32::try_from(status.exit_code()).unwrap_or(-1), text))
            });
            let _delivered = tx.send(result);
        });
        let timeout = Duration::from_secs(
            u64::from(req.timeout_secs.unwrap_or(MAX_TERMINAL_TIMEOUT_SECS as u32))
                .clamp(1, MAX_TERMINAL_TIMEOUT_SECS),
        );
        let completed = match tokio::time::timeout(timeout, &mut rx).await {
            Ok(result) => result,
            Err(_)
                if self
                    .pty_sessions()
                    .iter()
                    .any(|session| session.exec_id == id && session.detached) =>
            {
                rx.await
            }
            Err(_) => {
                self.sessions.finish(&id);
                let _reaped = rx.await;
                return Err(AppError::Cancelled(
                    "Interactive terminal time limit reached".into(),
                ));
            }
        };
        let (exit_code, stdout) = completed
            .map_err(|_| AppError::Internal("Terminal worker ended without a result".into()))??;
        Ok(TerminalExecResult {
            exec_id: id,
            cwd: cwd.to_string_lossy().into_owned(),
            command: req.command.clone(),
            exit_code,
            stdout,
            stderr: String::new(),
            stored_output_id: None,
            duration_ms: u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
        })
    }
}
