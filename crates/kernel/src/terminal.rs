//! 职责：定义交互终端尺寸、控制动作与活跃会话契约。
//! 边界与依赖：公共 IPC 类型，仅依赖 serde 与 ts-rs，不持有进程资源。
//! 核心不变量：尺寸在边界校验；会话只在真实进程存活期间出现在列表中。

use crate::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSize {
    pub rows: u16,
    pub cols: u16,
}

impl TerminalSize {
    pub fn validate(self) -> AppResult<Self> {
        if self.rows == 0 || self.cols == 0 || self.rows > 500 || self.cols > 1000 {
            return Err(AppError::InvalidInput(
                "Terminal size must be 1..500 rows and 1..1000 columns".into(),
            ));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TerminalSignal {
    Stop,
    Kill,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSessionInfo {
    pub exec_id: String,
    pub conversation_id: Option<String>,
    pub command: String,
    pub cwd: String,
    pub size: TerminalSize,
    pub detached: bool,
}
