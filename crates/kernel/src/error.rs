//! 职责：定义跨边界错误、稳定错误码和可呈现的错误载荷。
//! 边界与依赖：供所有 crate 共用，不依赖驱动或界面实现。
//! 核心不变量：同一错误码只代表一种含义，错误来源和原因不得丢失。

use serde::{Deserialize, Serialize, Serializer};
use std::panic::Location;
use thiserror::Error;
use ts_rs::TS;

pub const DRAFT_REVISION_CONFLICT: &str = "STO-409";
pub const SSH_DISCONNECT_REMOTE_UNCONFIRMED: &str = "SSH-033";
pub type AppResult<T> = Result<T, AppError>;

/// Rewrites Windows `\` separators to `/` so a path reads and compares the same on Win/Unix.
pub fn normalize_path_separators(path: &str) -> String {
    path.replace('\\', "/")
}

/// Classification of every backend error (repair-plan Section 7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    UserFixable,
    Transient,
    Bug,
}

/// Wire representation of `AppError` shared with the frontend via `ts-rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppErrorPayload {
    pub code: String,
    pub class: ErrorClass,
    pub message: String,
    pub detail: String,
    pub causes: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_file: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_line: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub module_path: Option<String>,
}

#[derive(Debug)]
pub struct CodedErrorMeta {
    pub detail: String,
    pub causes: Vec<String>,
    pub run_id: Option<String>,
    pub source_file: Option<String>,
    pub source_line: Option<u32>,
    pub module_path: Option<String>,
}

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Storage error: {0}")]
    Storage(String),
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Invalid input: {0}")]
    InvalidInput(String),
    #[error("Gateway error: {0}")]
    Gateway(String),
    #[error("Browser error: {0}")]
    Browser(String),
    #[error("Approval rejected: {0}")]
    ApprovalRejected(String),
    #[error("Cancelled: {0}")]
    Cancelled(String),
    #[error("Loop broken: {0}")]
    LoopBroken(String),
    #[error("SSH error: {0}")]
    Ssh(String),
    #[error("Internal error: {0}")]
    Internal(String),
    #[error("[{code}] {}", meta.detail)]
    Coded {
        code: String,
        class: ErrorClass,
        meta: Box<CodedErrorMeta>,
    },
    #[error("Bug [{code}]: {}", meta.detail)]
    Bug {
        code: String,
        meta: Box<CodedErrorMeta>,
    },
}

impl AppError {
    #[track_caller]
    pub fn coded(code: impl Into<String>, class: ErrorClass, detail: impl Into<String>) -> Self {
        let loc = Location::caller();
        Self::Coded {
            code: code.into(),
            class,
            meta: Box::new(CodedErrorMeta {
                detail: detail.into(),
                causes: Vec::new(),
                run_id: None,
                source_file: Some(normalize_path_separators(loc.file())),
                source_line: Some(loc.line()),
                module_path: None,
            }),
        }
    }
    pub fn bug(
        code: impl Into<String>,
        detail: impl Into<String>,
        file: &'static str,
        line: u32,
    ) -> Self {
        let norm = normalize_path_separators(file);
        Self::Bug {
            code: code.into(),
            meta: Box::new(CodedErrorMeta {
                detail: detail.into(),
                causes: vec![format!("at {norm}:{line}")],
                run_id: None,
                source_file: Some(norm),
                source_line: Some(line),
                module_path: None,
            }),
        }
    }
    fn promote_to_coded(self) -> Self {
        match self {
            s @ (Self::Coded { .. } | Self::Bug { .. }) => s,
            other => Self::Coded {
                code: other.code().to_string(),
                class: other.class(),
                meta: Box::new(CodedErrorMeta {
                    detail: other.detail().to_string(),
                    causes: Vec::new(),
                    run_id: None,
                    source_file: None,
                    source_line: None,
                    module_path: None,
                }),
            },
        }
    }
    pub fn with_cause(self, cause: impl Into<String>) -> Self {
        let mut s = self.promote_to_coded();
        if let Self::Coded { meta, .. } | Self::Bug { meta, .. } = &mut s {
            meta.causes.push(cause.into());
        }
        s
    }
    // integration-test-hook: crates/kernel/tests/protocol_tests.rs
    pub fn with_run_id(self, id: impl Into<String>) -> Self {
        let mut s = self.promote_to_coded();
        if let Self::Coded { meta, .. } | Self::Bug { meta, .. } = &mut s {
            meta.run_id = Some(id.into());
        }
        s
    }

    pub fn with_module(self, module: impl Into<String>) -> Self {
        let mut s = self.promote_to_coded();
        if let Self::Coded { meta, .. } | Self::Bug { meta, .. } = &mut s {
            meta.module_path = Some(module.into());
        }
        s
    }

    pub fn code(&self) -> &str {
        match self {
            Self::Storage(_) => "STO-001",
            Self::NotFound(_) => "STO-404",
            Self::InvalidInput(_) => "APP-400",
            Self::Gateway(_) => "NET-001",
            Self::Browser(_) => "BRW-001",
            Self::ApprovalRejected(_) => "GRD-001",
            Self::Cancelled(_) => "RUN-499",
            Self::LoopBroken(_) => "RUN-508",
            Self::Ssh(_) => "SSH-001",
            Self::Internal(_) => "APP-500",
            Self::Coded { code, .. } | Self::Bug { code, .. } => code.as_str(),
        }
    }

    pub fn class(&self) -> ErrorClass {
        match self {
            Self::InvalidInput(_) | Self::NotFound(_) | Self::ApprovalRejected(_) => {
                ErrorClass::UserFixable
            }
            Self::Coded { class, .. } => *class,
            Self::Bug { .. } => ErrorClass::Bug,
            _ => ErrorClass::Transient,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Storage(s)
            | Self::NotFound(s)
            | Self::InvalidInput(s)
            | Self::Gateway(s)
            | Self::Browser(s)
            | Self::ApprovalRejected(s)
            | Self::Cancelled(s)
            | Self::LoopBroken(s)
            | Self::Ssh(s)
            | Self::Internal(s) => s.as_str(),
            Self::Coded { meta, .. } | Self::Bug { meta, .. } => meta.detail.as_str(),
        }
    }

    pub fn causes(&self) -> &[String] {
        match self {
            Self::Coded { meta, .. } | Self::Bug { meta, .. } => meta.causes.as_slice(),
            _ => &[],
        }
    }
    pub fn run_id(&self) -> Option<&str> {
        match self {
            Self::Coded { meta, .. } | Self::Bug { meta, .. } => meta.run_id.as_deref(),
            _ => None,
        }
    }
    pub fn source_file(&self) -> Option<&str> {
        match self {
            Self::Coded { meta, .. } | Self::Bug { meta, .. } => meta.source_file.as_deref(),
            _ => None,
        }
    }
    pub fn source_line(&self) -> Option<u32> {
        match self {
            Self::Coded { meta, .. } | Self::Bug { meta, .. } => meta.source_line,
            _ => None,
        }
    }
    pub fn module_path(&self) -> Option<&str> {
        match self {
            Self::Coded { meta, .. } | Self::Bug { meta, .. } => meta.module_path.as_deref(),
            _ => None,
        }
    }

    pub fn to_payload(&self) -> AppErrorPayload {
        AppErrorPayload {
            code: self.code().to_string(),
            class: self.class(),
            message: self.to_string(),
            detail: self.detail().to_string(),
            causes: self.causes().to_vec(),
            run_id: self.run_id().map(ToString::to_string),
            source_file: self.source_file().map(ToString::to_string),
            source_line: self.source_line(),
            module_path: self.module_path().map(ToString::to_string),
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_payload().serialize(serializer)
    }
}
impl From<serde_json::Error> for AppError {
    #[track_caller]
    fn from(err: serde_json::Error) -> Self {
        Self::coded(
            "APP-501",
            ErrorClass::Transient,
            format!("JSON serialization error: {err}"),
        )
    }
}
impl From<std::io::Error> for AppError {
    #[track_caller]
    fn from(err: std::io::Error) -> Self {
        Self::coded(
            "APP-502",
            ErrorClass::Transient,
            format!("I/O error: {err}"),
        )
    }
}

/// Offensive invariant assertion (Rule 13 & Section 7.1).
#[macro_export]
macro_rules! bug {
    ($code:expr, $($arg:tt)+) => {{
        let detail = format!($($arg)+);
        #[cfg(any(test, debug_assertions))]
        { panic!("BUG [{}]: {} (at {}:{})", $code, detail, file!(), line!()); }
        #[cfg(not(any(test, debug_assertions)))]
        { $crate::AppError::bug($code, detail, file!(), line!()).with_module(module_path!()) }
    }};
}
