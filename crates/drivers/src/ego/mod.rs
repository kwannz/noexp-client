mod driver_impl;
pub mod ego_lite;
pub mod picker;
pub mod script;
#[cfg(any(test, feature = "test-mocks"))]
pub mod tests;

pub use ego_lite::{EgoLiteConfig, EgoLiteDriver, DEFAULT_SCRIPT_TIMEOUT_MS};
pub use kernel::BrowserDriver;
pub use script::{
    build_compound_script, build_compound_script_with_profile, clean_and_truncate_snapshot,
    summarize_snapshot, DEFAULT_MAX_SNAPSHOT_CHARS, TAB_URL_STEP_LOG_PREFIX,
};
