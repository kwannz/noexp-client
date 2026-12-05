//! 职责：统一各外壳的既有终端、pi 关闭入口，并显式完成 SSH 清理。
//! 边界与依赖：协调既有终端、pi 与 SSH 生命周期，不依赖最后一个 Arc 的 Drop。
//! 核心不变量：即使调用者保留上下文或随后删除数据目录，已确认的本地连接仍已关闭。

use crate::AppContext;
use kernel::AppResult;

impl AppContext {
    pub async fn shutdown(&self) -> AppResult<()> {
        self.shutdown_terminals();
        self.pi.shutdown().await;
        let result = self.ssh.shutdown().await;
        if let Err(error) = &result {
            tracing::error!(
                code = %error.code(),
                error = %error,
                "Application SSH shutdown remains unconfirmed"
            );
        }
        result
    }
}
