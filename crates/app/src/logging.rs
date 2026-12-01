use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, OnceLock};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use kernel::{AppError, AppResult, ErrorClass, LogSink};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Section 7.2: Log files are retained for 14 days and capped at 200 MB total.
pub const LOG_RETENTION_DAYS: i64 = 14;
pub const LOG_MAX_TOTAL_BYTES: u64 = 200 * 1024 * 1024;
pub const LOG_DIR_NAME: &str = "logs";
const LOG_FILE_PREFIX: &str = "noexp-";
const LOG_FILE_SUFFIX: &str = ".log";

static LOGGING_INIT: Once = Once::new();

struct DailyWriterState {
    open_date: NaiveDate,
    file: File,
    bytes_since_retention: u64,
}

/// Daily-rolling file writer under `<data_dir>/logs/noexp-YYYY-MM-DD.log`.
/// Enforces age & total-size log retention on every runtime daily rotation and
/// whenever cumulative written bytes reach `max_total_bytes`.
#[derive(Clone)]
pub struct DailyFileWriter {
    logs_dir: PathBuf,
    max_days: i64,
    max_total_bytes: u64,
    state: Arc<Mutex<Option<DailyWriterState>>>,
}

impl DailyFileWriter {
    pub fn new(logs_dir: PathBuf) -> Self {
        Self::with_retention(logs_dir, LOG_RETENTION_DAYS, LOG_MAX_TOTAL_BYTES)
    }

    pub fn with_retention(logs_dir: PathBuf, max_days: i64, max_total_bytes: u64) -> Self {
        Self {
            logs_dir,
            max_days,
            max_total_bytes: max_total_bytes.max(1),
            state: Arc::new(Mutex::new(None)),
        }
    }

    pub fn current_log_path(&self, date: NaiveDate) -> PathBuf {
        self.logs_dir
            .join(format!("{LOG_FILE_PREFIX}{}{LOG_FILE_SUFFIX}", date.format("%Y-%m-%d")))
    }

    fn write_bytes(&self, buf: &[u8]) -> io::Result<usize> {
        self.write_bytes_at(Utc::now().date_naive(), buf)
    }

    fn write_bytes_at(&self, today: NaiveDate, buf: &[u8]) -> io::Result<usize> {
        let should_enforce = {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let rotated = match guard.as_ref() {
                Some(st) => st.open_date != today,
                None => true,
            };
            if rotated {
                // Close previous day's file handle before opening the new day's file and pruning.
                *guard = None;
                fs::create_dir_all(&self.logs_dir)?;
                let path = self.current_log_path(today);
                let file = OpenOptions::new().create(true).append(true).open(&path)?;
                *guard = Some(DailyWriterState {
                    open_date: today,
                    file,
                    bytes_since_retention: 0,
                });
            }
            if let Some(st) = guard.as_mut() {
                st.file.write_all(buf)?;
                st.bytes_since_retention =
                    st.bytes_since_retention.saturating_add(buf.len() as u64);
                let hit_byte_cap = st.bytes_since_retention >= self.max_total_bytes;
                if hit_byte_cap {
                    st.bytes_since_retention = 0;
                }
                rotated || hit_byte_cap
            } else {
                return Err(io::Error::other("daily log file state unavailable"));
            }
        };

        if should_enforce {
            // Mutex is dropped before pruning; `emit_tracing = false` avoids re-entrant logging.
            if let Err(err) = enforce_log_retention_for_date(
                &self.logs_dir,
                today,
                self.max_days,
                self.max_total_bytes,
                Some(today),
                false,
            ) {
                let _ignored_stderr =
                    writeln!(io::stderr(), "[noexp-logging] runtime log retention error: {err}");
            }
        }
        Ok(buf.len())
    }

    fn flush_inner(&self) -> io::Result<()> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(st) = guard.as_mut() {
            st.file.flush()?;
        }
        Ok(())
    }
}

pub struct DailyFileWriteGuard {
    writer: DailyFileWriter,
}

impl Write for DailyFileWriteGuard {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writer.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush_inner()
    }
}

impl<'a> MakeWriter<'a> for DailyFileWriter {
    type Writer = DailyFileWriteGuard;

    fn make_writer(&'a self) -> Self::Writer {
        DailyFileWriteGuard {
            writer: self.clone(),
        }
    }
}

/// Unified `LogSink` implementation routing records into `tracing` (Section 7.3).
#[derive(Debug, Default, Clone, Copy)]
pub struct TracingLogSink;

impl LogSink for TracingLogSink {
    fn write_record(&self, level: &str, module: &str, message: &str) {
        match level.to_ascii_lowercase().as_str() {
            "error" => tracing::error!(module = %module, "{message}"),
            "warn" | "warning" => tracing::warn!(module = %module, "{message}"),
            "debug" => tracing::debug!(module = %module, "{message}"),
            _ => tracing::info!(module = %module, "{message}"),
        }
    }
}

fn parse_log_file_date(file_name: &str) -> Option<NaiveDate> {
    let inner = file_name
        .strip_prefix(LOG_FILE_PREFIX)?
        .strip_suffix(LOG_FILE_SUFFIX)?;
    NaiveDate::parse_from_str(inner, "%Y-%m-%d").ok()
}

/// Enforces 14-day age expiry and 200 MB total cap on `<data_dir>/logs/noexp-*.log`.
/// Returns the number of log files pruned.
pub fn enforce_log_retention(
    logs_dir: &Path,
    now: DateTime<Utc>,
    max_days: i64,
    max_total_bytes: u64,
) -> AppResult<usize> {
    enforce_log_retention_for_date(
        logs_dir,
        now.date_naive(),
        max_days,
        max_total_bytes,
        None,
        true,
    )
}

fn enforce_log_retention_for_date(
    logs_dir: &Path,
    today: NaiveDate,
    max_days: i64,
    max_total_bytes: u64,
    preserve_active_date: Option<NaiveDate>,
    emit_tracing: bool,
) -> AppResult<usize> {
    if !logs_dir.exists() {
        return Ok(0);
    }

    let cutoff_date = today - Duration::days(max_days.max(0));
    let mut entries: Vec<(NaiveDate, PathBuf, u64)> = Vec::new();
    let mut pruned = 0usize;

    let read_dir = fs::read_dir(logs_dir).map_err(|err| {
        AppError::coded(
            "APP-010",
            ErrorClass::UserFixable,
            format!("Failed to inspect logs directory '{}'", logs_dir.display()),
        )
        .with_cause(err.to_string())
    })?;

    for item in read_dir {
        let entry = match item {
            Ok(e) => e,
            Err(err) => {
                if emit_tracing {
                    tracing::warn!(code = "APP-010", error = %err, "Failed to read log directory entry");
                }
                continue;
            }
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(file_date) = parse_log_file_date(name) else {
            continue;
        };
        let size = match entry.metadata() {
            Ok(meta) => meta.len(),
            Err(err) => {
                if emit_tracing {
                    tracing::warn!(
                        code = "APP-010",
                        file = %path.display(),
                        error = %err,
                        "Failed to stat log file during retention check"
                    );
                }
                0
            }
        };

        if file_date < cutoff_date && preserve_active_date != Some(file_date) {
            match fs::remove_file(&path) {
                Ok(()) => pruned += 1,
                Err(err) => {
                    if emit_tracing {
                        tracing::warn!(
                            code = "APP-011",
                            file = %path.display(),
                            error = %err,
                            "Failed to remove expired log file"
                        );
                    }
                }
            }
        } else {
            entries.push((file_date, path, size));
        }
    }

    // Sort oldest -> newest so total-size eviction always removes the oldest files first.
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut total_bytes: u64 = entries.iter().map(|(_, _, sz)| *sz).sum();

    for (file_date, path, size) in entries {
        if total_bytes <= max_total_bytes {
            break;
        }
        if preserve_active_date == Some(file_date) {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => {
                total_bytes = total_bytes.saturating_sub(size);
                pruned += 1;
            }
            Err(err) => {
                if emit_tracing {
                    tracing::warn!(
                        code = "APP-011",
                        file = %path.display(),
                        error = %err,
                        "Failed to evict log file exceeding total retention cap"
                    );
                }
            }
        }
    }

    Ok(pruned)
}

fn resolve_log_retention_config() -> (i64, u64) {
    let max_days = match std::env::var("NOEXP_LOG_RETENTION_DAYS") {
        Ok(raw) => match raw.trim().parse::<i64>() {
            Ok(days) if days >= 0 => days,
            Ok(_) | Err(_) => LOG_RETENTION_DAYS,
        },
        Err(_) => LOG_RETENTION_DAYS,
    };
    let max_bytes = match std::env::var("NOEXP_LOG_MAX_BYTES") {
        Ok(raw) => match raw.trim().parse::<u64>() {
            Ok(bytes) if bytes > 0 => bytes,
            Ok(_) | Err(_) => LOG_MAX_TOTAL_BYTES,
        },
        Err(_) => LOG_MAX_TOTAL_BYTES,
    };
    (max_days, max_bytes)
}

/// Initializes process-wide `tracing` logging writing structured JSON lines to
/// `<data_dir>/logs/noexp-YYYY-MM-DD.log` (and compact console output in debug builds).
pub fn init_logging(data_dir: &Path) -> AppResult<PathBuf> {
    let logs_dir = data_dir.join(LOG_DIR_NAME);
    fs::create_dir_all(&logs_dir).map_err(|err| {
        AppError::coded(
            "APP-012",
            ErrorClass::UserFixable,
            format!("Failed to create logs directory '{}'", logs_dir.display()),
        )
        .with_cause(err.to_string())
    })?;

    let (max_days, max_total_bytes) = resolve_log_retention_config();
    let pruned = enforce_log_retention(&logs_dir, Utc::now(), max_days, max_total_bytes)?;

    let logs_dir_clone = logs_dir.clone();
    LOGGING_INIT.call_once(move || {
        let env_filter = EnvFilter::try_from_env("NOEXP_LOG")
            .or_else(|_| EnvFilter::try_from_default_env())
            .unwrap_or_else(|_| EnvFilter::new("info"));

        let file_writer =
            DailyFileWriter::with_retention(logs_dir_clone, max_days, max_total_bytes);
        let file_layer = tracing_subscriber::fmt::layer()
            .json()
            .with_ansi(false)
            .with_target(true)
            .with_current_span(true)
            .with_span_list(true)
            .with_writer(file_writer);

        let enable_console = cfg!(debug_assertions)
            || std::env::var("NOEXP_LOG_CONSOLE")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);

        let registry = tracing_subscriber::registry()
            .with(env_filter)
            .with(file_layer);

        if enable_console {
            let console_layer = tracing_subscriber::fmt::layer()
                .compact()
                .with_target(true);
            if let Err(err) = registry.with(console_layer).try_init() {
                // Global subscriber already installed by test harness or outer runtime.
                tracing::debug!(error = %err, "tracing subscriber already initialized");
            }
        } else if let Err(err) = registry.try_init() {
            tracing::debug!(error = %err, "tracing subscriber already initialized");
        }
    });

    if pruned > 0 {
        tracing::info!(
            code = "APP-013",
            pruned,
            logs_dir = %logs_dir.display(),
            "Pruned expired or oversized log files on startup"
        );
    }

    Ok(logs_dir)
}

/// Reads up to `max_lines` most recent log lines from `<data_dir>/logs/noexp-*.log`
/// for local diagnostic snapshots.
pub fn read_recent_log_lines(data_dir: &Path, max_lines: usize) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let logs_dir = data_dir.join(LOG_DIR_NAME);
    let Ok(read_dir) = fs::read_dir(&logs_dir) else {
        return Vec::new();
    };
    let mut dated_files: Vec<(NaiveDate, PathBuf)> = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            if let Some(date) = parse_log_file_date(name) {
                dated_files.push((date, path));
            }
        }
    }
    dated_files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut collected = Vec::new();
    for (_, path) in dated_files {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        for line in raw.lines().rev() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                collected.push(trimmed.to_string());
                if collected.len() >= max_lines {
                    collected.reverse();
                    return collected;
                }
            }
        }
    }
    collected.reverse();
    collected
}

/// Per-process authentication header for local monitor ingest endpoints.
pub const REPORTER_TOKEN_HEADER: &str = "x-noexp-reporter-token";

static PROCESS_REPORTER_TOKEN: OnceLock<String> = OnceLock::new();

/// Returns the per-process random 64-hex-char token attached to local ingest requests.
pub fn process_reporter_token() -> &'static str {
    PROCESS_REPORTER_TOKEN
        .get_or_init(|| {
            format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            )
        })
        .as_str()
}

fn redact_prefixed_token(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        out.push_str("[REDACTED]");
        let after = &rest[pos + prefix.len()..];
        let token_len = after
            .bytes()
            .take_while(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')
            })
            .count();
        rest = &after[token_len..];
    }
    out.push_str(rest);
    out
}

fn redact_kv_secret(input: &str, key_marker: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let marker_lower = key_marker.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel_pos) = lower[cursor..].find(&marker_lower) {
        let abs_pos = cursor + rel_pos;
        let val_start = abs_pos + key_marker.len();
        out.push_str(&input[cursor..val_start]);
        let after = &input[val_start..];
        let trimmed_ws_len = after
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'"' || *b == b'\'')
            .count();
        out.push_str(&after[..trimmed_ws_len]);
        let val_body = &after[trimmed_ws_len..];
        let secret_len = val_body
            .bytes()
            .take_while(|b| {
                !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b',' | b'}' | b';')
            })
            .count();
        out.push_str("[REDACTED]");
        cursor = val_start + trimmed_ws_len + secret_len;
    }
    out.push_str(&input[cursor..]);
    out
}

/// Redacts API keys, Bearer tokens, and secret key-value assignments from a diagnostic log line.
pub fn sanitize_log_line(raw: &str) -> String {
    let mut s = raw.to_string();
    for prefix in ["sk-ant-", "sk-proj-", "sk-", "Bearer ", "bearer "] {
        s = redact_prefixed_token(&s, prefix);
    }
    for marker in [
        "api_key=",
        "apiKey=",
        "api_key:",
        "apiKey:",
        "\"api_key\":",
        "\"apiKey\":",
        "x-api-key:",
        "x-api-key=",
        "authorization:",
        "password=",
        "\"password\":",
        "password:",
        "token=",
        "\"token\":",
        "token:",
        "secret=",
        "\"secret\":",
        "secret:",
    ] {
        s = redact_kv_secret(&s, marker);
    }
    s
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn enforces_14_day_and_200mb_log_retention_policies() {
        let dir = tempdir().expect("tempdir");
        let logs_dir = dir.path().join("logs");
        fs::create_dir_all(&logs_dir).expect("create logs dir");

        let now = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
        // 1. Expired (>14 days old)
        let expired = logs_dir.join("noexp-2026-11-10.log");
        fs::write(&expired, vec![b'a'; 100]).expect("write expired");

        // 2. Three recent files totaling 300 bytes; cap at 200 bytes must evict oldest recent file.
        let recent_old = logs_dir.join("noexp-2026-11-28.log");
        let recent_mid = logs_dir.join("noexp-2026-11-29.log");
        let recent_new = logs_dir.join("noexp-2026-12-01.log");
        fs::write(&recent_old, vec![b'b'; 100]).expect("write recent_old");
        fs::write(&recent_mid, vec![b'c'; 100]).expect("write recent_mid");
        fs::write(&recent_new, vec![b'd'; 100]).expect("write recent_new");

        // Non-matching file must be ignored.
        let unrelated = logs_dir.join("notes.txt");
        fs::write(&unrelated, "keep me").expect("write unrelated");

        let pruned = enforce_log_retention(&logs_dir, now, LOG_RETENTION_DAYS, 200)
            .expect("enforce retention");
        assert_eq!(pruned, 2, "must prune 1 expired file + 1 oldest file over size cap");
        assert!(!expired.exists(), "expired >14d log must be deleted");
        assert!(!recent_old.exists(), "oldest file exceeding byte cap must be evicted");
        assert!(recent_mid.exists(), "newer file within cap must remain");
        assert!(recent_new.exists(), "newest file within cap must remain");
        assert!(unrelated.exists(), "unrelated files must not be touched");
    }

    #[test]
    fn daily_file_writer_creates_and_appends_to_dated_log_file() {
        let dir = tempdir().expect("tempdir");
        let logs_dir = dir.path().join("logs");
        let writer = DailyFileWriter::new(logs_dir.clone());
        let mut handle = writer.make_writer();
        writeln!(handle, "{{\"event\":\"test_log\"}}").expect("write log line");
        handle.flush().expect("flush");

        let today_path = writer.current_log_path(Utc::now().date_naive());
        assert!(today_path.exists(), "daily log file must be created");
        let content = fs::read_to_string(&today_path).expect("read log");
        assert!(content.contains("test_log"));
    }

    #[test]
    fn daily_file_writer_enforces_retention_on_runtime_day_rollover() {
        let dir = tempdir().expect("tempdir");
        let logs_dir = dir.path().join("logs");
        fs::create_dir_all(&logs_dir).expect("create logs dir");

        let d1 = NaiveDate::from_ymd_opt(2026, 11, 28).expect("d1");
        let d2 = NaiveDate::from_ymd_opt(2026, 11, 29).expect("d2");
        let d3 = NaiveDate::from_ymd_opt(2026, 11, 30).expect("d3");

        let p1 = logs_dir.join("noexp-2026-11-28.log");
        let p2 = logs_dir.join("noexp-2026-11-29.log");
        let p3 = logs_dir.join("noexp-2026-11-30.log");

        // Runtime cap: 250 bytes across daily files.
        let writer = DailyFileWriter::with_retention(logs_dir.clone(), LOG_RETENTION_DAYS, 250);
        let chunk = vec![b'x'; 120];

        // Day 1 (120B <= 250B): kept
        writer.write_bytes_at(d1, &chunk).expect("write d1");
        assert!(p1.exists());

        // Day 2 (240B <= 250B): both d1 and d2 kept
        writer.write_bytes_at(d2, &chunk).expect("write d2");
        assert!(p1.exists());
        assert!(p2.exists());

        // Day 3 rollover (360B > 250B): runtime rollover must immediately delete oldest (d1)
        writer.write_bytes_at(d3, &chunk).expect("write d3");
        assert!(
            !p1.exists(),
            "oldest log file noexp-2026-11-28.log must be deleted on runtime day rollover"
        );
        assert!(p2.exists(), "newer d2 log within 250B cap must remain");
        assert!(p3.exists(), "active d3 log must remain");
    }
}
