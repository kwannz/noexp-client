use std::path::PathBuf;

use app::AppContext;
use kernel::AppResult;

/// Configuration for the local HTTP shell (full axum router/auth/sandbox implemented in Stage 2B).
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub db_path: PathBuf,
    pub dist_dir: PathBuf,
    pub port: u16,
}

pub fn init_context(db_path: impl AsRef<std::path::Path>) -> AppResult<AppContext> {
    AppContext::open(db_path)
}
