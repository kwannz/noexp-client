//! Code-level anti-hallucination Run Grounding Ledger & Read-Before-Edit gate
//! (`crates/core/src/guard/grounding.rs`, Layer 0).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 0`): imports only `std`, `kernel`, and sibling
//! `workspace_sandbox`. Records real file reads, file edits, and command execution receipts
//! during a run, and blocks edits to existing workspace files that have not been read yet.

use std::path::Path;

use kernel::{AppError, AppResult, ErrorClass};

use crate::guard::workspace_sandbox::resolve_sandboxed_path;

const TEST_COMMAND_MARKERS: &[&str] = &[
    "cargo test",
    "cargo nextest",
    "pnpm test",
    "pnpm run test",
    "pnpm test:ts",
    "npm test",
    "npm run test",
    "yarn test",
    "npx vitest",
    "npx jest",
    "vitest",
    "jest",
    "pytest",
    "node --test",
    "go test",
    "python -m unittest",
    "python3 -m unittest",
    "mvn test",
    "gradle test",
    "dotnet test",
    "rspec",
    "phpunit",
    "ctest",
];

const BUILD_CHECK_COMMAND_MARKERS: &[&str] = &[
    "cargo check",
    "cargo build",
    "cargo clippy",
    "pnpm build",
    "pnpm run build",
    "pnpm typecheck",
    "pnpm check",
    "npm run build",
    "npm run typecheck",
    "yarn build",
    "tsc",
    "npx tsc",
    "vite build",
    "npx vite build",
    "node scripts/check.mjs",
    "go build",
    "mvn package",
    "mvn compile",
    "gradle build",
    "dotnet build",
    "make",
];

/// Verified or failed terminal command receipt captured during a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandReceipt {
    pub command: String,
    pub exit_code: i32,
    pub summary: String,
}

/// Per-run ground-truth ledger of files actually read, files actually edited, and commands
/// actually executed (split into `exit_code == 0` verified vs non-zero failed).
/// Tracks monotonic operation sequence numbers so any file edit invalidates stale prior
/// test/build passes until a fresh post-edit verification command succeeds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunGroundingLedger {
    read_files: Vec<String>,
    edited_files: Vec<String>,
    verified_commands: Vec<CommandReceipt>,
    failed_commands: Vec<CommandReceipt>,
    next_seq: u64,
    last_edit_seq: u64,
    last_verified_test_seq: Option<u64>,
    last_verified_build_seq: Option<u64>,
}

impl RunGroundingLedger {
    pub fn new() -> Self {
        Self::default()
    }

    fn bump_seq(&mut self) -> u64 {
        self.next_seq = self.next_seq.saturating_add(1);
        self.next_seq
    }

    /// Normalizes `target_path` inside `workspace_root` and records it as genuinely read.
    pub fn record_read_file(
        &mut self,
        workspace_root: &Path,
        target_path: &Path,
    ) -> AppResult<String> {
        let rel = normalize_workspace_rel_path(workspace_root, target_path, false)?;
        self.record_read_rel(&rel);
        Ok(rel)
    }

    /// Records a pre-normalized relative path as read (deduplicated, order-preserving).
    pub fn record_read_rel(&mut self, rel_path: &str) {
        let norm = normalize_rel_string(rel_path);
        if !norm.is_empty() && !self.read_files.iter().any(|p| p == &norm) {
            self.read_files.push(norm);
        }
    }

    /// Normalizes `target_path` inside `workspace_root` and records it as genuinely edited.
    pub fn record_edited_file(
        &mut self,
        workspace_root: &Path,
        target_path: &Path,
    ) -> AppResult<String> {
        let rel = normalize_workspace_rel_path(workspace_root, target_path, true)?;
        self.record_edited_rel(&rel);
        Ok(rel)
    }

    /// Records a pre-normalized relative path as edited and advances `last_edit_seq`,
    /// invalidating any stale prior test/build verification receipts.
    pub fn record_edited_rel(&mut self, rel_path: &str) {
        let norm = normalize_rel_string(rel_path);
        if !norm.is_empty() {
            if !self.edited_files.iter().any(|p| p == &norm) {
                self.edited_files.push(norm);
            }
            self.last_edit_seq = self.bump_seq();
        }
    }

    /// Records a real command execution result. Only `exit_code == 0` enters `verified_commands`.
    pub fn record_command_result(&mut self, command: &str, exit_code: i32, summary: &str) {
        let clean_cmd = command.trim().to_string();
        if clean_cmd.is_empty() {
            return;
        }
        let seq = self.bump_seq();
        let receipt = CommandReceipt {
            command: clean_cmd,
            exit_code,
            summary: summary.trim().to_string(),
        };
        if exit_code == 0 {
            if is_test_command(&receipt.command) {
                self.last_verified_test_seq = Some(seq);
            }
            if is_build_or_check_command(&receipt.command) {
                self.last_verified_build_seq = Some(seq);
            }
            self.verified_commands.push(receipt);
        } else {
            self.failed_commands.push(receipt);
        }
    }

    pub fn has_read(&self, rel_path: &str) -> bool {
        let norm = normalize_rel_string(rel_path);
        self.read_files.iter().any(|p| p == &norm)
    }

    pub fn has_edited(&self, rel_path: &str) -> bool {
        let norm = normalize_rel_string(rel_path);
        if norm.is_empty() {
            return false;
        }
        let suffix = format!("/{norm}");
        self.edited_files
            .iter()
            .any(|p| p == &norm || p.ends_with(&suffix))
    }

    /// Returns `true` iff a genuine test command succeeded (`exit_code == 0`) AFTER the latest
    /// file edit in this run (stale pre-edit passes are automatically invalidated).
    pub fn has_verified_test_run(&self) -> bool {
        self.last_verified_test_seq
            .is_some_and(|seq| seq > self.last_edit_seq)
    }

    /// Returns `true` iff at least one failed test command was recorded in this run.
    pub fn has_failed_test_run(&self) -> bool {
        self.failed_commands
            .iter()
            .any(|r| is_test_command(&r.command))
    }

    /// Returns `true` iff a genuine build/check command succeeded (`exit_code == 0`) AFTER the
    /// latest file edit in this run.
    pub fn has_verified_build_or_check(&self) -> bool {
        self.last_verified_build_seq
            .is_some_and(|seq| seq > self.last_edit_seq)
    }

    /// Returns `true` iff at least one failed build/check/typecheck command was recorded.
    pub fn has_failed_build_or_check(&self) -> bool {
        self.failed_commands
            .iter()
            .any(|r| is_build_or_check_command(&r.command))
    }

    pub fn read_files(&self) -> &[String] {
        &self.read_files
    }

    pub fn edited_files(&self) -> &[String] {
        &self.edited_files
    }

    pub fn verified_commands(&self) -> &[CommandReceipt] {
        &self.verified_commands
    }

    pub fn failed_commands(&self) -> &[CommandReceipt] {
        &self.failed_commands
    }

    /// Returns deduplicated verified command strings suitable for `WorkflowState.verified_commands`.
    pub fn verified_command_strings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for receipt in &self.verified_commands {
            if !out.iter().any(|c| c == &receipt.command) {
                out.push(receipt.command.clone());
            }
        }
        out
    }

    /// Merges a delegated child sub-run's grounding ledger into this parent ledger while
    /// preserving post-edit verification sequence ordering (Rule 5 / #221).
    pub fn merge_from(&mut self, child: &Self) {
        for rel in &child.read_files {
            self.record_read_rel(rel);
        }
        for rel in &child.edited_files {
            self.record_edited_rel(rel);
        }
        for receipt in &child.failed_commands {
            self.failed_commands.push(receipt.clone());
        }
        for receipt in &child.verified_commands {
            self.verified_commands.push(receipt.clone());
        }
        if child.has_verified_test_run() {
            self.last_verified_test_seq = Some(self.bump_seq());
        }
        if child.has_verified_build_or_check() {
            self.last_verified_build_seq = Some(self.bump_seq());
        }
    }
}

/// Normalizes a relative path string (`\` -> `/`, trims leading `./` and redundant slashes).
pub fn normalize_rel_string(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    while let Some(rest) = s.strip_prefix('/') {
        s = rest.to_string();
    }
    s
}

/// Resolves `target_path` through the Layer 0 workspace sandbox and returns its canonical
/// forward-slash path relative to `workspace_root`.
pub fn normalize_workspace_rel_path(
    workspace_root: &Path,
    target_path: &Path,
    for_write: bool,
) -> AppResult<String> {
    let resolved = resolve_sandboxed_path(workspace_root, target_path, for_write)?;
    let canonical_root = std::fs::canonicalize(workspace_root).map_err(|err| {
        AppError::InvalidInput(format!(
            "Failed to canonicalize workspace root '{}': {err}",
            workspace_root.display()
        ))
    })?;
    let rel = resolved.strip_prefix(&canonical_root).unwrap_or(&resolved);
    Ok(normalize_rel_string(&rel.to_string_lossy()))
}

/// Code-level **Read-Before-Edit** enforcement gate.
///
/// - Always runs `resolve_sandboxed_path(workspace_root, target_path, true)` first so path
///   escapes (`GRD-030`) and sensitive paths (`GRD-031`) are blocked unconditionally.
/// - Creating a brand-new file (`!resolved.exists()`) is permitted without a prior read.
/// - Modifying an existing file (`resolved.exists()`) requires that `ledger` already recorded
///   a `workspace_read_file` for the same canonical relative path; otherwise returns structured
///   error `GRD-040` guiding the model to read the file first.
pub fn check_read_before_edit(
    ledger: &RunGroundingLedger,
    workspace_root: &Path,
    target_path: &Path,
) -> AppResult<String> {
    let resolved = resolve_sandboxed_path(workspace_root, target_path, true)?;
    let canonical_root = std::fs::canonicalize(workspace_root).map_err(|err| {
        AppError::InvalidInput(format!(
            "Failed to canonicalize workspace root '{}': {err}",
            workspace_root.display()
        ))
    })?;
    let rel = normalize_rel_string(
        &resolved
            .strip_prefix(&canonical_root)
            .unwrap_or(&resolved)
            .to_string_lossy(),
    );

    if !resolved.exists() {
        return Ok(rel);
    }

    if ledger.has_read(&rel) {
        return Ok(rel);
    }

    Err(AppError::coded(
        "GRD-040",
        ErrorClass::UserFixable,
        format!(
            "Read-Before-Edit blocked: existing file '{rel}' has not been read in this run. \
             Call `workspace_read_file` on '{rel}' before editing it."
        ),
    ))
}

fn is_test_command(cmd: &str) -> bool {
    command_matches_any_marker(cmd, TEST_COMMAND_MARKERS)
}

fn is_build_or_check_command(cmd: &str) -> bool {
    command_matches_any_marker(cmd, BUILD_CHECK_COMMAND_MARKERS)
}

/// Flags indicating the command only printed help/version/listing or skipped execution (`--no-run`).
const NON_EXECUTING_FLAGS: &[&str] = &[
    "--help",
    "-h",
    "--version",
    "-v",
    "--no-run",
    "--list",
    "--dry-run",
];

fn has_unquoted_logical_or(cmd: &str) -> bool {
    let bytes = cmd.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double && b == b'|' && bytes.get(i + 1) == Some(&b'|') {
            return true;
        }
        i += 1;
    }
    false
}

fn segment_has_non_executing_flag(normalized_lower: &str) -> bool {
    let tokens: Vec<&str> = normalized_lower.split_whitespace().collect();
    if tokens
        .iter()
        .any(|tok| NON_EXECUTING_FLAGS.contains(tok))
    {
        return true;
    }
    // `make -n` is dry-run
    tokens.first() == Some(&"make") && tokens.iter().any(|tok| *tok == "-n")
}

/// Splits a shell command line into sub-command segments (`&&`, `;`, `|`), strips
/// leading `env` / `KEY=VAL` environment assignments, rejects `||` short-circuit/failure-masking
/// chains (`true || cargo test`, `cargo test || true`) and `--help`/`--no-run`/`--list`/`--dry-run`
/// flags, and checks whether the actual executable invocation starts with any canonical marker.
fn command_matches_any_marker(cmd: &str, markers: &[&str]) -> bool {
    if has_unquoted_logical_or(cmd) {
        return false;
    }
    for raw_segment in split_command_segments(cmd) {
        let stripped = strip_leading_env_assignments(raw_segment);
        if stripped.is_empty() {
            continue;
        }
        let normalized = stripped
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        if segment_has_non_executing_flag(&normalized) {
            continue;
        }
        for marker in markers {
            if matches_marker_prefix(&normalized, marker) {
                return true;
            }
        }
    }
    false
}

fn split_command_segments(cmd: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let bytes = cmd.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double {
            if b == b';' || b == b'\n' {
                segments.push(&cmd[start..i]);
                i += 1;
                start = i;
                continue;
            }
            if (b == b'&' && bytes.get(i + 1) == Some(&b'&'))
                || (b == b'|' && bytes.get(i + 1) == Some(&b'|'))
            {
                segments.push(&cmd[start..i]);
                i += 2;
                start = i;
                continue;
            }
            if b == b'|' {
                segments.push(&cmd[start..i]);
                i += 1;
                start = i;
                continue;
            }
        }
        i += 1;
    }
    if start <= cmd.len() {
        segments.push(&cmd[start..]);
    }
    segments
}

fn strip_leading_env_assignments(segment: &str) -> &str {
    let mut rest = segment.trim();
    loop {
        if let Some(after_env) = rest
            .strip_prefix("env ")
            .or_else(|| rest.strip_prefix("env\t"))
        {
            rest = after_env.trim_start();
            continue;
        }
        let first_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let first_tok = &rest[..first_end];
        if is_env_assignment(first_tok) {
            rest = rest[first_end..].trim_start();
            continue;
        }
        break;
    }
    rest
}

fn is_env_assignment(token: &str) -> bool {
    let Some((key, _val)) = token.split_once('=') else {
        return false;
    };
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !key.as_bytes()[0].is_ascii_digit()
}

fn matches_marker_prefix(normalized_lower: &str, marker: &str) -> bool {
    let Some(rest) = normalized_lower.strip_prefix(marker) else {
        return false;
    };
    rest.is_empty() || rest.starts_with(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_separates_verified_and_failed_command_receipts() {
        let mut ledger = RunGroundingLedger::new();
        ledger.record_command_result("cargo test -p core", 101, "1 failed");
        assert!(!ledger.has_verified_test_run());
        assert!(ledger.has_failed_test_run());

        ledger.record_command_result("cargo test -p core", 0, "110 passed");
        assert!(ledger.has_verified_test_run());
        assert_eq!(ledger.verified_commands().len(), 1);
        assert_eq!(ledger.failed_commands().len(), 1);
    }
}
