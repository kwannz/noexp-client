pub mod ego;
pub mod ssh;

pub use ego::{
    build_compound_script, clean_and_truncate_snapshot, summarize_snapshot, EgoLiteConfig,
    EgoLiteDriver, DEFAULT_MAX_SNAPSHOT_CHARS, DEFAULT_SCRIPT_TIMEOUT_MS,
};
pub use ssh::{SystemSshExecutor, DEFAULT_SSH_TIMEOUT_SECS};

#[cfg(any(test, feature = "test-mocks"))]
pub use ego::tests::mock::MockBrowserDriver;
#[cfg(any(test, feature = "test-mocks"))]
pub use ssh::tests::mock::MockSshExecutor;
