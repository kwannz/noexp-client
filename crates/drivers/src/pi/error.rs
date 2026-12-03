//! 职责：统一管理 `drivers::pi` 子系统的带编号错误定义（`PI-001`..`PI-008`）及向 `kernel::AppError` 的转换。
//! 边界与依赖：位于 `crates/drivers/src/pi`，是全仓库唯一持有 `"PI-001"`..`"PI-008"` 字面量的生产文件（遵守 GOV-023 规则 13）。
//! 核心不变量/约束：每个错误码对应唯一明确语义且不跨文件重复硬编码字面量；哈希不匹配与沙箱缺失映射为 `UserFixable`，帧损坏映射为 `Bug`。

use std::fmt;
use std::path::PathBuf;

use kernel::{AppError, ErrorClass};

pub(crate) const CODE_MISSING_BINARY: &str = "PI-001";
pub(crate) const CODE_HASH_MISMATCH: &str = "PI-002";
pub(crate) const CODE_FRAMING: &str = "PI-003";
pub(crate) const CODE_PROTOCOL: &str = "PI-004";
pub(crate) const CODE_TRANSPORT: &str = "PI-005";
pub(crate) const CODE_SANDBOX: &str = "PI-006";
pub(crate) const CODE_SESSION_LOCKED: &str = "PI-007";
pub(crate) const CODE_POOL_EXHAUSTED: &str = "PI-008";

/// Typed error family for the confined `pi` RPC driver (`ADR-018`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PiError {
    MissingBinary {
        detail: String,
    },
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    Framing {
        detail: String,
    },
    Protocol {
        detail: String,
    },
    Transport {
        detail: String,
    },
    SandboxUnavailable {
        detail: String,
    },
    SessionLocked {
        path: PathBuf,
        detail: String,
    },
    PoolExhausted {
        detail: String,
    },
}

impl PiError {
    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs verifies PI-001..PI-008 error codes.
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingBinary { .. } => CODE_MISSING_BINARY,
            Self::HashMismatch { .. } => CODE_HASH_MISMATCH,
            Self::Framing { .. } => CODE_FRAMING,
            Self::Protocol { .. } => CODE_PROTOCOL,
            Self::Transport { .. } => CODE_TRANSPORT,
            Self::SandboxUnavailable { .. } => CODE_SANDBOX,
            Self::SessionLocked { .. } => CODE_SESSION_LOCKED,
            Self::PoolExhausted { .. } => CODE_POOL_EXHAUSTED,
        }
    }

    pub(crate) fn class(&self) -> ErrorClass {
        match self {
            Self::MissingBinary { .. }
            | Self::HashMismatch { .. }
            | Self::SandboxUnavailable { .. } => ErrorClass::UserFixable,
            Self::Framing { .. } => ErrorClass::Bug,
            Self::Protocol { .. }
            | Self::Transport { .. }
            | Self::SessionLocked { .. }
            | Self::PoolExhausted { .. } => ErrorClass::Transient,
        }
    }

    pub(crate) fn into_app_error(self) -> AppError {
        let code = self.code();
        let class = self.class();
        AppError::coded(code, class, self.to_string())
    }
}

impl fmt::Display for PiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingBinary { detail } => write!(f, "pi sidecar binary unavailable: {detail}"),
            Self::HashMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "pi binary SHA-256 verification failed for '{}': expected {expected}, got {actual}",
                path.display()
            ),
            Self::Framing { detail } => write!(f, "pi JSONL framing violation: {detail}"),
            Self::Protocol { detail } => write!(f, "pi RPC protocol error: {detail}"),
            Self::Transport { detail } => write!(f, "pi subprocess transport error: {detail}"),
            Self::SandboxUnavailable { detail } => {
                write!(f, "pi OS confinement unavailable or rejected: {detail}")
            }
            Self::SessionLocked { path, detail } => write!(
                f,
                "pi session file '{}' is locked: {detail}",
                path.display()
            ),
            Self::PoolExhausted { detail } => {
                write!(f, "pi warm process pool unavailable: {detail}")
            }
        }
    }
}

impl std::error::Error for PiError {}

impl From<PiError> for AppError {
    fn from(err: PiError) -> Self {
        err.into_app_error()
    }
}
