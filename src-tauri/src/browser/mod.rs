pub mod ego_lite;
pub mod script;
#[cfg(test)]
mod tests;

use async_trait::async_trait;

use crate::error::AppError;
use crate::models::{BrowserAction, BrowserExecResult, BrowserSpaceState, BrowserSpaceStatus};

pub use ego_lite::{EgoLiteConfig, EgoLiteDriver, DEFAULT_SCRIPT_TIMEOUT_MS};
pub use script::{
    build_compound_script, clean_and_truncate_snapshot, summarize_snapshot,
    DEFAULT_MAX_SNAPSHOT_CHARS,
};
#[cfg(test)]
pub use tests::mock::MockBrowserDriver;

#[async_trait]
pub trait BrowserDriver: Send + Sync {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError>;

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError>;

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError>;

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError>;

    async fn set_space_status(
        &self,
        _space_id: &str,
        _status: BrowserSpaceStatus,
    ) -> Result<(), AppError> {
        Ok(())
    }

    async fn health_check(&self) -> Result<String, AppError> {
        Ok("browser driver ready".to_string())
    }
}
