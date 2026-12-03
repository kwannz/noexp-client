//! File-redaction integration tests own their process and initialize the real global logger
//! once. Their INFO events must be enabled regardless of the invoking shell's NOEXP_LOG or
//! RUST_LOG filter; production filter selection is deliberately unchanged.
use std::path::{Path, PathBuf};

pub fn init(data_dir: &Path) -> PathBuf {
    std::env::set_var("NOEXP_LOG", "info");
    app::init_logging(data_dir).expect("init real logging with the test's INFO filter")
}
