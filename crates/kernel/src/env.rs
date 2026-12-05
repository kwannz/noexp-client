//! 职责：集中登记和解析所有 NOEXP 环境配置（XC-10）。
//! 边界与依赖：仅依赖标准环境读取与 kernel 错误类型，各产品入口复用同一注册表。
//! 核心不变量：无效值明确报错，README 表与注册表同步，凭据默认使用本地文件。
//!
//! Every variable the Rust code reads is declared here exactly once, with its name, type,
//! default, parse rule and a one-line description; nothing outside this file names a
//! `NOEXP_*` variable (`pnpm check` rule 19). Parsing is strict: a value that does not follow
//! the variable's rule is a `CFG-001` error naming the variable, never a silent default. The
//! README table of variables is generated from this file (`node scripts/check-env-registry.mjs
//! --write`), and rule 19 fails when the two differ.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::error::{AppError, AppResult, ErrorClass};

/// A boolean switch: `1`/`true` mean on, `0`/`false` mean off, unset means `default`.
pub struct FlagVar {
    pub name: &'static str,
    pub default: bool,
    pub doc: &'static str,
}

/// A whole number written in ASCII digits only, within `min..=max`; unset means `default`.
pub struct CountVar {
    pub name: &'static str,
    pub default: u64,
    pub min: u64,
    pub max: u64,
    pub doc: &'static str,
}

/// One of a fixed set of words; unset means `default` (a description, not a value).
pub struct ChoiceVar {
    pub name: &'static str,
    pub choices: &'static [&'static str],
    pub default: &'static str,
    pub doc: &'static str,
}

/// UTF-8 text whose meaning the reading crate checks (it reports a bad value with
/// [`TextVar::invalid`]); unset means `default` (a description).
pub struct TextVar {
    pub name: &'static str,
    pub default: &'static str,
    pub doc: &'static str,
}

/// A comma-separated list; entries are trimmed and empty entries skipped; unset means empty.
pub struct ListVar {
    pub name: &'static str,
    pub doc: &'static str,
}

/// A file system path, read as raw OS text; the reading crate checks what the path must be.
pub struct PathVar {
    pub name: &'static str,
    pub default: &'static str,
    pub doc: &'static str,
}

/// A value fixed when the binary is compiled (`option_env!`), not read at run time.
pub struct BuildVar {
    pub name: &'static str,
    pub value: Option<&'static str>,
    pub doc: &'static str,
}

fn invalid(name: &str, rule: impl std::fmt::Display) -> AppError {
    AppError::coded(
        "CFG-001",
        ErrorClass::UserFixable,
        format!("{name} must be {rule}"),
    )
}

/// The variable's value as UTF-8 text; `None` when unset, `CFG-001` when not UTF-8.
fn read_text(name: &str, rule: &str) -> AppResult<Option<String>> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(invalid(name, rule)),
    }
}

impl FlagVar {
    pub fn get(&self) -> AppResult<bool> {
        const RULE: &str = "1, 0, true or false";
        match read_text(self.name, RULE)?.as_deref() {
            None => Ok(self.default),
            Some("1" | "true") => Ok(true),
            Some("0" | "false") => Ok(false),
            Some(_) => Err(invalid(self.name, RULE)),
        }
    }
}

impl CountVar {
    pub fn get(&self) -> AppResult<u64> {
        let rule = format!(
            "a whole number from {} to {} written in digits only",
            self.min, self.max
        );
        let Some(raw) = read_text(self.name, &rule)? else {
            return Ok(self.default);
        };
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid(self.name, rule));
        }
        match raw.parse::<u64>() {
            Ok(value) if (self.min..=self.max).contains(&value) => Ok(value),
            _ => Err(invalid(self.name, rule)),
        }
    }
}

impl ChoiceVar {
    /// The chosen word, or `None` when unset.
    pub fn get(&self) -> AppResult<Option<&'static str>> {
        let rule = format!("one of {}", self.choices.join(", "));
        match read_text(self.name, &rule)? {
            None => Ok(None),
            Some(value) => self
                .choices
                .iter()
                .copied()
                .find(|choice| *choice == value)
                .map(Some)
                .ok_or_else(|| invalid(self.name, rule)),
        }
    }
}

impl TextVar {
    pub fn get(&self) -> AppResult<Option<String>> {
        read_text(self.name, "UTF-8 text")
    }

    /// The `CFG-001` error for a value that breaks `rule`, checked by the reading crate.
    pub fn invalid(&self, rule: impl std::fmt::Display) -> AppError {
        invalid(self.name, rule)
    }
}

impl ListVar {
    pub fn get(&self) -> AppResult<Vec<String>> {
        let Some(raw) = read_text(self.name, "UTF-8 text")? else {
            return Ok(Vec::new());
        };
        Ok(raw
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(str::to_string)
            .collect())
    }
}

impl PathVar {
    pub fn get(&self) -> Option<OsString> {
        std::env::var_os(self.name)
    }
}

impl BuildVar {
    /// The compiled-in value, trimmed; `None` when it was unset or blank at build time.
    pub fn get(&self) -> Option<&'static str> {
        self.value.map(str::trim).filter(|value| !value.is_empty())
    }
}

pub const TEST_MODE: FlagVar = FlagVar {
    name: "NOEXP_TEST_MODE",
    default: false,
    doc: "Marks a test run: memory secret storage is allowed, tool binaries are not auto-discovered and the loopback test gateway is allowed.",
};

pub const SECRET_BACKEND: ChoiceVar = ChoiceVar {
    name: "NOEXP_SECRET_BACKEND",
    choices: &["file", "memory"],
    default: "file",
    doc: "Secret storage: an owner-only 0600 file beside the database; memory is available only in test mode.",
};

pub const DATA_DIR: PathVar = PathVar {
    name: "NOEXP_DATA_DIR",
    default: "the system app data directory",
    doc: "Absolute directory for an isolated desktop run: database, lock, logs, file credentials and a private WebView.",
};

pub const DIST_DIR: PathVar = PathVar {
    name: "NOEXP_DIST_DIR",
    default: "./dist, then dist next to the server executable",
    doc: "Frontend build the HTTP server serves; empty means unset.",
};

pub const ALLOWED_HOSTS: ListVar = ListVar {
    name: "NOEXP_ALLOWED_HOSTS",
    doc: "Extra Host headers the HTTP server accepts; it never changes the bind address.",
};

pub const WORKSPACE_DOCUMENTS_DIR: PathVar = PathVar {
    name: "NOEXP_WORKSPACE_DOCUMENTS_DIR",
    default: "the user's Documents folder (Documents in the data directory in test mode)",
    doc: "Folder under which new managed workspaces are created.",
};

pub const LOG: TextVar = TextVar {
    name: "NOEXP_LOG",
    default: "RUST_LOG, then info",
    doc: "Log filter directives (tracing EnvFilter syntax) for the log file and console.",
};

pub const LOG_CONSOLE: FlagVar = FlagVar {
    name: "NOEXP_LOG_CONSOLE",
    default: false,
    doc: "Also print logs to the console in a release build (debug builds always do).",
};

pub const LOG_RETENTION_DAYS: CountVar = CountVar {
    name: "NOEXP_LOG_RETENTION_DAYS",
    default: 14,
    min: 0,
    max: 36_500,
    doc: "Days a daily log file is kept.",
};

pub const LOG_MAX_BYTES: CountVar = CountVar {
    name: "NOEXP_LOG_MAX_BYTES",
    default: 209_715_200,
    min: 1,
    max: u64::MAX,
    doc: "Total size of the log directory, in bytes, above which the oldest log files are deleted.",
};

pub const HOOK_ACTIVE: FlagVar = FlagVar {
    name: "NOEXP_HOOK_ACTIVE",
    default: false,
    doc:
        "Set to 1 by noexp on the lifecycle hook commands it runs; while on, no further hooks fire.",
};

pub const SANDBOX_EXEC_BIN: PathVar = PathVar {
    name: "NOEXP_SANDBOX_EXEC_BIN",
    default: "/usr/bin/sandbox-exec",
    doc: "macOS sandbox-exec binary that confines terminal commands.",
};

pub const PI_BIN: PathVar = PathVar {
    name: "NOEXP_PI_BIN",
    default: "noexp-pi beside the executable, then third_party/pi/dist/<platform>/package/pi",
    doc: "Pinned pi coding-agent binary run in confined RPC mode (ADR-018); SHA-256 verified before spawn.",
};

pub const CUA_DRIVER_BIN: PathVar = PathVar {
    name: "NOEXP_CUA_DRIVER_BIN",
    default: "cua-driver in ~/.local/bin, ~/.cargo/bin, PATH, /opt/homebrew/bin or /usr/local/bin",
    doc:
        "cua-driver executable run in persistent MCP stdio mode for desktop Computer Use (CUA-01).",
};

pub const SPEECH_BIN: PathVar = PathVar {
    name: "NOEXP_SPEECH_BIN",
    default: "/usr/bin/say on macOS; espeak-ng, then espeak, on Linux",
    doc: "Speech engine that renders narration (CREAO-09); it must take the same arguments as the platform's default engine.",
};

pub const WHISPER_BIN: PathVar = PathVar {
    name: "NOEXP_WHISPER_BIN",
    default: "whisper-cli in /opt/homebrew/bin, /usr/local/bin or /usr/bin",
    doc: "whisper.cpp command-line program that transcribes audio offline (CREAO-15).",
};

pub const WHISPER_MODEL: PathVar = PathVar {
    name: "NOEXP_WHISPER_MODEL",
    default: "none; offline transcription is unavailable until it is set",
    doc: "whisper.cpp GGML model file used for offline transcription (CREAO-15).",
};

pub const FFMPEG_BIN: PathVar = PathVar {
    name: "NOEXP_FFMPEG_BIN",
    default: "ffmpeg in /opt/homebrew/bin, /usr/local/bin or /usr/bin",
    doc: "FFmpeg program that encodes the video studio's MP4 export when the window cannot record video (CREAO-14).",
};

pub const TEST_GATEWAY_ADDR: TextVar = TextVar {
    name: "NOEXP_TEST_GATEWAY_ADDR",
    default: "the real model gateway",
    doc: "Numeric loopback socket address of a local test gateway; needs NOEXP_TEST_MODE=1 and a build with the test-gateway feature.",
};

pub const TEST_GATEWAY_FIRST_BYTE_MS: CountVar = CountVar {
    name: "NOEXP_TEST_GATEWAY_FIRST_BYTE_MS",
    default: 60_000,
    min: 0,
    max: u64::MAX,
    doc: "First-byte timeout, in milliseconds, for the loopback test gateway.",
};

pub const TEST_SIGN_IN_WAIT_MS: CountVar = CountVar {
    name: "NOEXP_TEST_SIGN_IN_WAIT_MS",
    default: 300_000,
    min: 1,
    max: 300_000,
    doc:
        "OAuth callback timeout in milliseconds; only used in test mode with test-gateway enabled.",
};

pub const UPDATE_PUBLIC_KEY: BuildVar = BuildVar {
    name: "NOEXP_UPDATE_PUBLIC_KEY",
    value: option_env!("NOEXP_UPDATE_PUBLIC_KEY"),
    doc: "Build time: updater signature public key; without it the desktop build has no updater.",
};

pub const UPDATE_ENDPOINT: BuildVar = BuildVar {
    name: "NOEXP_UPDATE_ENDPOINT",
    value: option_env!("NOEXP_UPDATE_ENDPOINT"),
    doc: "Build time: default update feed URL offered in Settings.",
};

/// The user's home directory on macOS, Linux and Windows: `HOME`, then `USERPROFILE`, trimmed;
/// an unset or blank variable is skipped, and `None` means neither names a directory.
pub fn home_dir() -> Option<PathBuf> {
    home_dir_from([std::env::var_os("HOME"), std::env::var_os("USERPROFILE")])
}

fn home_dir_from(values: [Option<OsString>; 2]) -> Option<PathBuf> {
    values.into_iter().flatten().find_map(|raw| {
        let path = raw
            .to_str()
            .map_or_else(|| PathBuf::from(&raw), |text| PathBuf::from(text.trim()));
        (!path.as_os_str().is_empty()).then_some(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_dir_prefers_home_then_userprofile_and_skips_blank_values() {
        let v = |s: &str| Some(OsString::from(s));
        assert_eq!(
            home_dir_from([v(" /home/a "), v(r"C:\Users\b")]),
            Some(PathBuf::from("/home/a"))
        );
        assert_eq!(
            home_dir_from([None, v(r" C:\Users\b ")]),
            Some(PathBuf::from(r"C:\Users\b"))
        );
        assert_eq!(
            home_dir_from([v("  "), v(r"C:\Users\b")]),
            Some(PathBuf::from(r"C:\Users\b"))
        );
        assert_eq!(home_dir_from([v(""), None]), None);
    }
}
