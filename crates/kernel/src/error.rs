use serde::{Deserialize, Serialize, Serializer};
use thiserror::Error;
use ts_rs::TS;

pub type AppResult<T> = Result<T, AppError>;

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
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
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
    #[error("[{code}] {detail}")]
    Coded { code: String, class: ErrorClass, detail: String, causes: Vec<String>, run_id: Option<String> },
    #[error("Bug [{code}]: {detail}")]
    Bug { code: String, detail: String, causes: Vec<String>, run_id: Option<String> },
}

impl AppError {
    pub fn coded(code: impl Into<String>, class: ErrorClass, detail: impl Into<String>) -> Self {
        Self::Coded { code: code.into(), class, detail: detail.into(), causes: Vec::new(), run_id: None }
    }

    pub fn bug(code: impl Into<String>, detail: impl Into<String>, file: &'static str, line: u32) -> Self {
        Self::Bug { code: code.into(), detail: detail.into(), causes: vec![format!("at {file}:{line}")], run_id: None }
    }

    pub fn with_cause(mut self, cause: impl Into<String>) -> Self {
        match &mut self {
            Self::Coded { causes, .. } | Self::Bug { causes, .. } => { causes.push(cause.into()); self }
            _ => Self::Coded {
                code: self.code().to_string(),
                class: self.class(),
                detail: self.detail().to_string(),
                causes: vec![cause.into()],
                run_id: self.run_id().map(ToString::to_string),
            },
        }
    }

    pub fn with_run_id(mut self, id: impl Into<String>) -> Self {
        match &mut self {
            Self::Coded { run_id, .. } | Self::Bug { run_id, .. } => { *run_id = Some(id.into()); self }
            _ => Self::Coded {
                code: self.code().to_string(),
                class: self.class(),
                detail: self.detail().to_string(),
                causes: Vec::new(),
                run_id: Some(id.into()),
            },
        }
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
            Self::InvalidInput(_) | Self::NotFound(_) | Self::ApprovalRejected(_) => ErrorClass::UserFixable,
            Self::Coded { class, .. } => *class,
            Self::Bug { .. } => ErrorClass::Bug,
            _ => ErrorClass::Transient,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Storage(s) | Self::NotFound(s) | Self::InvalidInput(s) | Self::Gateway(s)
            | Self::Browser(s) | Self::ApprovalRejected(s) | Self::Cancelled(s) | Self::LoopBroken(s)
            | Self::Ssh(s) | Self::Internal(s) | Self::Coded { detail: s, .. }
            | Self::Bug { detail: s, .. } => s.as_str(),
        }
    }

    pub fn causes(&self) -> &[String] {
        match self {
            Self::Coded { causes, .. } | Self::Bug { causes, .. } => causes.as_slice(),
            _ => &[],
        }
    }

    pub fn run_id(&self) -> Option<&str> {
        match self {
            Self::Coded { run_id, .. } | Self::Bug { run_id, .. } => run_id.as_deref(),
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
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_payload().serialize(serializer)
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::coded("APP-501", ErrorClass::Transient, format!("JSON serialization error: {err}"))
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::coded("APP-502", ErrorClass::Transient, format!("I/O error: {err}"))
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
        { $crate::AppError::bug($code, detail, file!(), line!()) }
    }};
}
