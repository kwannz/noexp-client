//! 职责：为 `PiProcess` 提供 `pi v1.8.0` RPC 扩展命令封装（`steer`、`follow_up`、`clear_queue`、`export_html`）。
//! 边界与依赖：位于 `crates/drivers/src/pi`，作为 `transport::PiProcess` 的方法扩展，复用其唯一 `send_command` 通道，不触碰进程派生。
//! 核心不变量/约束：所有命令均带显式超时与严格 JSON 负载构造；不绕过 `PiProcess::send_command` 协议校验。

use std::path::{Path, PathBuf};
use std::time::Duration;

use kernel::AppResult;
use serde_json::{json, Value};

use super::error::PiError;
use super::transport::PiProcess;

fn queue_message_payload(message: &str, images: &[Value]) -> Value {
    let mut payload = json!({ "message": message });
    if !images.is_empty() {
        payload["images"] = Value::Array(images.to_vec());
    }
    payload
}

fn extract_string_list(val: Option<&Value>) -> Vec<String> {
    match val.and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(|item| {
                item.as_str().map(str::to_string).or_else(|| {
                    item.get("message")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
            })
            .collect(),
        None => Vec::new(),
    }
}

impl PiProcess {
    /// Queues a steering message delivered after the current tool execution batch (`pi` RPC `steer`).
    pub async fn steer(
        &self,
        message: &str,
        images: &[Value],
        timeout: Duration,
    ) -> AppResult<Value> {
        let resp = self
            .send_command("steer", queue_message_payload(message, images), timeout)
            .await?;
        Ok(resp.data.unwrap_or(Value::Null))
    }

    /// Queues a follow-up message delivered after the agent finishes its current run (`pi` RPC `follow_up`).
    pub async fn follow_up(
        &self,
        message: &str,
        images: &[Value],
        timeout: Duration,
    ) -> AppResult<Value> {
        let resp = self
            .send_command("follow_up", queue_message_payload(message, images), timeout)
            .await?;
        Ok(resp.data.unwrap_or(Value::Null))
    }

    /// Clears all pending steering and follow-up messages inside `pi` (`pi` RPC `clear_queue`).
    /// Returns `(steering, follow_up)` messages in FIFO order so callers can restore them to the editor.
    pub async fn clear_queue(&self, timeout: Duration) -> AppResult<(Vec<String>, Vec<String>)> {
        let resp = self.send_command("clear_queue", json!({}), timeout).await?;
        let data = resp.data.unwrap_or(Value::Null);
        let steering = extract_string_list(data.get("steering"));
        let follow_up = extract_string_list(data.get("followUp"));
        Ok((steering, follow_up))
    }

    /// Exports the active `pi` session to a standalone HTML file (`pi` RPC `export_html`).
    pub async fn export_html(
        &self,
        output_path: Option<&Path>,
        timeout: Duration,
    ) -> AppResult<PathBuf> {
        let payload = match output_path {
            Some(path) => json!({ "outputPath": path.to_string_lossy() }),
            None => json!({}),
        };
        let resp = self.send_command("export_html", payload, timeout).await?;
        let data = resp.data.unwrap_or(Value::Null);
        let raw_path =
            data.get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| PiError::Protocol {
                    detail: "pi export_html response missing 'path' field".to_string(),
                })?;
        Ok(PathBuf::from(raw_path))
    }
}
