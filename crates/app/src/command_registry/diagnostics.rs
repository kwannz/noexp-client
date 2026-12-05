//! 职责：PE10-LOG-01 记录所有命令入口的失败上下文。
//! 边界与依赖：只读取命令名、运行/会话标识与错误，不序列化命令或凭据参数。
//! 核心不变量：HTTP 与本机入口共用日志规则，落盘继续经过唯一全局脱敏器。

use super::*;
use std::time::Instant;

pub(super) fn record_failure(
    result: &AppResult<Value>,
    command: &str,
    source: CommandSource,
    conversation_id: Option<&str>,
    run_id: Option<&str>,
    started: Instant,
) {
    if let Err(error) = result {
        tracing::warn!(code = error.code(), command, conversation_id, run_id,
            transport = match source { CommandSource::Native => "local", CommandSource::Http { .. } => "http" },
            elapsed_ms = started.elapsed().as_millis() as u64,
            reason = %kernel::redact(&error.to_string()), "Application command failed");
    }
}

pub(super) fn command_ids(cmd: &Command) -> (Option<&str>, Option<&str>) {
    match cmd {
        Command::SendMessage { req } => (Some(&req.conversation_id), None),
        Command::RetryMessageWithModel { req } => (Some(&req.conversation_id), None),
        Command::CancelRun { run_id } => (None, Some(run_id)),
        Command::GetConversationTree { conversation_id } => (Some(conversation_id), None),
        Command::ExecuteTerminalCommand { req } => {
            (req.conversation_id.as_deref(), req.exec_id.as_deref())
        }
        _ => (None, None),
    }
}
