//! 职责：声明命令行 JSONL 输入输出及会话参数。
//! 边界与依赖：只依赖 kernel 的运行事件、审批决定与权限类型。
//! 核心不变量：拒绝未知字段；所有工具、模型与审批仍由 AppContext 执行。

use kernel::{AskDecision, PermissionMode, RunEvent};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PromptOptions {
    pub cwd: Option<String>,
    pub ssh: Option<String>,
    pub model: Option<String>,
    pub mode: Option<PermissionMode>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RpcInboundFrame {
    Prompt {
        prompt: String,
        #[serde(default)]
        options: PromptOptions,
    },
    Steer {
        text: String,
    },
    FollowUp {
        text: String,
    },
    ResolveAsk {
        #[serde(rename = "requestId")]
        request_id: String,
        decision: AskDecision,
    },
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RpcOutcome {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RpcOutboundFrame {
    Event { event: RunEvent },
    Done { outcome: RpcOutcome },
    Error { code: String, message: String },
}
