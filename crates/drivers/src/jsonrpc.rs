//! 职责：提供面向持久化 stdio JSON-RPC 2.0 子进程的严格 LF 分帧器与请求/通知会话封装。
//! 边界与依赖：位于 `crates/drivers`，子进程统一且仅经 `crate::process` 派生与整树回收。
//! 核心不变量/约束：严格按 `0x0A`（兼容 `\r\n`）切分单帧（上限 32 MiB）；任何超时、取消、断流、畸形帧或句柄丢弃均立即终止整个子进程树。

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::process::{self, ManagedChild, ProcessSpec};

pub const MAX_JSONRPC_LINE_BYTES: usize = 32 * 1024 * 1024;
const READ_CHUNK_BYTES: usize = 8192;
const STDERR_TAIL_CAP: usize = 8192;

#[derive(Debug)]
pub enum JsonRpcError {
    Spawn {
        detail: String,
    },
    TimedOut {
        after_ms: u64,
    },
    Cancelled,
    TransportClosed {
        stderr_tail: String,
    },
    Framing {
        detail: String,
    },
    RemoteError {
        code: i64,
        message: String,
        data: Option<Value>,
    },
}

impl fmt::Display for JsonRpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { detail } => f.write_str(detail),
            Self::TimedOut { after_ms } => write!(f, "JSON-RPC call timed out after {after_ms}ms"),
            Self::Cancelled => f.write_str("JSON-RPC call cancelled"),
            Self::TransportClosed { stderr_tail } => match stderr_tail.trim() {
                "" => f.write_str("JSON-RPC child closed stdio unexpectedly"),
                tail => write!(f, "JSON-RPC child closed stdio unexpectedly: {tail}"),
            },
            Self::Framing { detail } => write!(f, "JSON-RPC framing violation: {detail}"),
            Self::RemoteError { code, message, .. } => {
                write!(f, "JSON-RPC error ({code}): {message}")
            }
        }
    }
}

impl std::error::Error for JsonRpcError {}

/// Strict LF (`0x0A`, optional `\r\n`) JSONL line framer that never splits on `U+2028`/`U+2029`.
pub struct JsonlFramer {
    buffer: Vec<u8>,
    ready: VecDeque<String>,
    limit: usize,
}

impl JsonlFramer {
    pub fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            ready: VecDeque::new(),
            limit,
        }
    }

    pub fn pop_ready(&mut self) -> Option<String> {
        self.ready.pop_front()
    }

    pub fn push_bytes(&mut self, chunk: &[u8]) -> Result<(), JsonRpcError> {
        let mut start = 0;
        for (idx, &byte) in chunk.iter().enumerate() {
            if byte != b'\n' {
                continue;
            }
            let seg = &chunk[start..idx];
            if self.buffer.len().saturating_add(seg.len()) > self.limit {
                return Err(JsonRpcError::Framing {
                    detail: format!("JSON-RPC line exceeded {} bytes", self.limit),
                });
            }
            self.buffer.extend_from_slice(seg);
            let mut raw = std::mem::take(&mut self.buffer);
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            if raw.is_empty() {
                return Err(JsonRpcError::Framing {
                    detail: "JSON-RPC stream contained an empty line".to_string(),
                });
            }
            let line = String::from_utf8(raw).map_err(|_| JsonRpcError::Framing {
                detail: "JSON-RPC line is not valid UTF-8".to_string(),
            })?;
            self.ready.push_back(line);
            start = idx + 1;
        }
        let tail = &chunk[start..];
        if self.buffer.len().saturating_add(tail.len()) > self.limit {
            return Err(JsonRpcError::Framing {
                detail: format!("JSON-RPC line exceeded {} bytes", self.limit),
            });
        }
        self.buffer.extend_from_slice(tail);
        Ok(())
    }

    pub fn has_partial_bytes(&self) -> bool {
        !self.buffer.is_empty()
    }
}

pub fn encode_jsonrpc_line<T: Serialize>(value: &T, limit: usize) -> Result<Vec<u8>, JsonRpcError> {
    let mut bytes = serde_json::to_vec(value).map_err(|err| JsonRpcError::Framing {
        detail: format!("failed to serialize JSON-RPC message: {err}"),
    })?;
    if bytes.is_empty() || bytes.len() > limit || bytes.contains(&b'\n') || bytes.contains(&b'\r') {
        return Err(JsonRpcError::Framing {
            detail: format!("invalid encoded JSON-RPC frame (len={})", bytes.len()),
        });
    }
    bytes.push(b'\n');
    Ok(bytes)
}

fn spawn_stderr_drain(mut pipe: ChildStderr, sink: Arc<Mutex<String>>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        while let Ok(n) = pipe.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let chunk = String::from_utf8_lossy(&buf[..n]);
            let mut guard = sink.lock().unwrap_or_else(|p| p.into_inner());
            guard.push_str(&chunk);
            if guard.len() > STDERR_TAIL_CAP {
                let keep_from = guard.len() - STDERR_TAIL_CAP;
                let aligned = guard
                    .char_indices()
                    .find(|(idx, _)| *idx >= keep_from)
                    .map_or(guard.len(), |(idx, _)| idx);
                guard.drain(..aligned);
            }
        }
    })
}

async fn wait_cancelled(rx: Option<&mut watch::Receiver<bool>>) {
    let Some(rx) = rx else {
        std::future::pending::<()>().await;
        return;
    };
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
            return;
        }
    }
}

pub(crate) struct StdioJsonRpcSession {
    child: ManagedChild,
    stdin: ChildStdin,
    stdout: ChildStdout,
    framer: JsonlFramer,
    stderr_tail: Arc<Mutex<String>>,
    stderr_task: JoinHandle<()>,
    next_id: u64,
}

impl StdioJsonRpcSession {
    pub(crate) fn spawn(spec: ProcessSpec) -> Result<Self, JsonRpcError> {
        let mut child = process::spawn(spec.stdin_piped()).map_err(|err| JsonRpcError::Spawn {
            detail: err.to_string(),
        })?;
        let stdin = child.take_stdin().ok_or_else(|| JsonRpcError::Spawn {
            detail: "spawned JSON-RPC child has no stdin pipe".to_string(),
        })?;
        let stdout = child.take_stdout().ok_or_else(|| JsonRpcError::Spawn {
            detail: "spawned JSON-RPC child has no stdout pipe".to_string(),
        })?;
        let stderr = child.take_stderr().ok_or_else(|| JsonRpcError::Spawn {
            detail: "spawned JSON-RPC child has no stderr pipe".to_string(),
        })?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let stderr_task = spawn_stderr_drain(stderr, Arc::clone(&stderr_tail));
        Ok(Self {
            child,
            stdin,
            stdout,
            framer: JsonlFramer::new(MAX_JSONRPC_LINE_BYTES),
            stderr_tail,
            stderr_task,
            next_id: 1,
        })
    }

    pub(crate) fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn current_stderr(&self) -> String {
        self.stderr_tail
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub(crate) async fn notify(
        &mut self,
        method: &str,
        params: Option<Value>,
    ) -> Result<(), JsonRpcError> {
        let payload = match params {
            Some(p) => json!({ "jsonrpc": "2.0", "method": method, "params": p }),
            None => json!({ "jsonrpc": "2.0", "method": method }),
        };
        let encoded = encode_jsonrpc_line(&payload, MAX_JSONRPC_LINE_BYTES)?;
        if self.stdin.write_all(&encoded).await.is_err() || self.stdin.flush().await.is_err() {
            if tokio::time::timeout(Duration::from_millis(50), &mut self.stderr_task)
                .await
                .is_err()
            {
                self.stderr_task.abort();
            }
            let stderr_tail = self.current_stderr();
            self.terminate().await;
            return Err(JsonRpcError::TransportClosed { stderr_tail });
        }
        Ok(())
    }

    pub(crate) async fn request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
        mut cancel_rx: Option<watch::Receiver<bool>>,
    ) -> Result<Value, JsonRpcError> {
        let req_id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let payload = json!({ "jsonrpc": "2.0", "id": req_id, "method": method, "params": params });
        let encoded = encode_jsonrpc_line(&payload, MAX_JSONRPC_LINE_BYTES)?;
        let after_ms = timeout.as_millis().min(u128::from(u64::MAX)) as u64;

        let outcome = tokio::select! {
            biased;
            () = wait_cancelled(cancel_rx.as_mut()) => Err(JsonRpcError::Cancelled),
            () = tokio::time::sleep(timeout) => Err(JsonRpcError::TimedOut { after_ms }),
            res = self.exchange(req_id, &encoded) => res,
        };
        if let Err(
            JsonRpcError::Cancelled
            | JsonRpcError::TimedOut { .. }
            | JsonRpcError::TransportClosed { .. }
            | JsonRpcError::Framing { .. },
        ) = &outcome
        {
            self.terminate().await;
        }
        outcome
    }

    async fn exchange(&mut self, req_id: u64, encoded: &[u8]) -> Result<Value, JsonRpcError> {
        if self.stdin.write_all(encoded).await.is_err() || self.stdin.flush().await.is_err() {
            // Drain any reply written before the child closed stdin.
        }
        let mut chunk = [0u8; READ_CHUNK_BYTES];
        loop {
            while let Some(line) = self.framer.pop_ready() {
                if let Some(reply) = Self::match_response_line(&line, req_id)? {
                    return reply;
                }
            }
            let read =
                self.stdout
                    .read(&mut chunk)
                    .await
                    .map_err(|_| JsonRpcError::TransportClosed {
                        stderr_tail: self.current_stderr(),
                    })?;
            if read == 0 {
                if tokio::time::timeout(Duration::from_millis(50), &mut self.stderr_task)
                    .await
                    .is_err()
                {
                    self.stderr_task.abort();
                }
                if self.framer.has_partial_bytes() {
                    return Err(JsonRpcError::Framing {
                        detail: "JSON-RPC stream ended with an unterminated partial line"
                            .to_string(),
                    });
                }
                return Err(JsonRpcError::TransportClosed {
                    stderr_tail: self.current_stderr(),
                });
            }
            self.framer.push_bytes(&chunk[..read])?;
        }
    }

    fn match_response_line(
        line: &str,
        expected_id: u64,
    ) -> Result<Option<Result<Value, JsonRpcError>>, JsonRpcError> {
        let msg: Value = serde_json::from_str(line).map_err(|err| JsonRpcError::Framing {
            detail: format!("invalid JSON: {err}"),
        })?;
        let obj = msg.as_object().ok_or_else(|| JsonRpcError::Framing {
            detail: "JSON-RPC message is not an object".to_string(),
        })?;
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(JsonRpcError::Framing {
                detail: "expected jsonrpc='2.0'".to_string(),
            });
        }
        if !obj.contains_key("id") && obj.get("method").and_then(Value::as_str).is_some() {
            return Ok(None);
        }
        let id = obj
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| JsonRpcError::Framing {
                detail: "JSON-RPC response has no integer id".to_string(),
            })?;
        if id != expected_id {
            return Err(JsonRpcError::Framing {
                detail: format!("JSON-RPC response id {id} != expected {expected_id}"),
            });
        }
        if let Some(err_val) = obj.get("error") {
            let err_obj = err_val.as_object().ok_or_else(|| JsonRpcError::Framing {
                detail: "JSON-RPC error is not an object".to_string(),
            })?;
            let code = err_obj.get("code").and_then(Value::as_i64).ok_or_else(|| {
                JsonRpcError::Framing {
                    detail: "JSON-RPC error has no integer code".to_string(),
                }
            })?;
            let message = err_obj
                .get("message")
                .and_then(Value::as_str)
                .ok_or_else(|| JsonRpcError::Framing {
                    detail: "JSON-RPC error has no string message".to_string(),
                })?
                .to_string();
            return Ok(Some(Err(JsonRpcError::RemoteError {
                code,
                message,
                data: err_obj.get("data").cloned(),
            })));
        }
        let result = obj
            .get("result")
            .cloned()
            .ok_or_else(|| JsonRpcError::Framing {
                detail: "JSON-RPC response has neither 'result' nor 'error'".to_string(),
            })?;
        Ok(Some(Ok(result)))
    }

    pub(crate) async fn terminate(&mut self) {
        self.child.terminate().await;
        self.stderr_task.abort();
    }
}

impl Drop for StdioJsonRpcSession {
    fn drop(&mut self) {
        self.stderr_task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framer_reassembles_split_utf8_ignores_u2028_and_rejects_bad_frames() {
        let mut framer = JsonlFramer::new(1024);
        let payload = json!({ "jsonrpc": "2.0", "id": 1, "result": { "txt": "你好\u{2028}🌍" } });
        let wire = encode_jsonrpc_line(&payload, 1024).expect("encode");
        for chunk in wire.chunks(3) {
            framer.push_bytes(chunk).expect("push chunk");
        }
        let line = framer.pop_ready().expect("complete line");
        assert!(!framer.has_partial_bytes());
        assert_eq!(serde_json::from_str::<Value>(&line).expect("json"), payload);
        assert!(JsonlFramer::new(64).push_bytes(b"\r\n").is_err());
        assert!(JsonlFramer::new(8).push_bytes(b"123456789\n").is_err());
    }
}
