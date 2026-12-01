//! Grounded Completion Gate (`crates/core/src/run/grounding_gate.rs`, Layer 2).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 2`): imports `crate::guard::grounding` (Layer 0).
//! Audits model completion replies against the real `RunGroundingLedger` so unverified claims
//! ("tests pass", "build succeeded", "modified `foo.rs`") are caught deterministically,
//! surfaced as `grounding_warnings`, and optionally routed into a single strict verification
//! follow-up pass when `strict_grounding == true`.

use crate::guard::grounding::{
    contains_bounded_pattern, contains_left_bounded_pattern, normalize_rel_string,
    RunGroundingLedger,
};

/// Category of an ungrounded assertion detected in a model reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroundingClaimKind {
    TestPassed,
    BuildSucceeded,
    FileEdited,
}

/// Single unverified claim matched against `RunGroundingLedger`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UngroundedClaim {
    pub kind: GroundingClaimKind,
    pub excerpt: String,
    pub warning: String,
}

/// Output of auditing a model reply against `RunGroundingLedger`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundingAuditResult {
    pub passed: bool,
    pub claims: Vec<UngroundedClaim>,
    pub grounding_warnings: Vec<String>,
    pub strict_follow_up_prompt: Option<String>,
}

const TEST_PASS_PATTERNS: &[&str] = &[
    "测试已通过",
    "测试全部通过",
    "所有测试通过",
    "所有测试均通过",
    "单测通过",
    "单元测试通过",
    "测试通过",
    "测试全绿",
    "tests pass",
    "tests passed",
    "all tests pass",
    "all tests passed",
    "unit tests pass",
    "unit tests passed",
    "cargo test passed",
    "cargo test succeeded",
    "pnpm test passed",
    "npm test passed",
    "pytest passed",
    "0 failed",
    "zero failures",
];

const TEST_NEGATION_PATTERNS: &[&str] = &[
    "未运行测试",
    "没有运行测试",
    "尚未运行测试",
    "未执行测试",
    "测试未通过",
    "测试失败",
    "无法运行测试",
    "未测试",
    "haven't run test",
    "have not run test",
    "did not run test",
    "didn't run test",
    "not yet tested",
    "tests failed",
    "test failed",
    "unable to run test",
    "cannot run test",
    "without running test",
];

const BUILD_SUCCESS_PATTERNS: &[&str] = &[
    "构建成功",
    "构建通过",
    "编译通过",
    "编译成功",
    "类型检查通过",
    "门禁全部通过",
    "build succeeded",
    "build passed",
    "builds cleanly",
    "compiled cleanly",
    "compiles cleanly",
    "compilation succeeded",
    "typecheck passed",
    "tsc passed",
    "cargo check passed",
    "cargo build succeeded",
    "pnpm build succeeded",
    "0 errors",
];

const BUILD_NEGATION_PATTERNS: &[&str] = &[
    "未构建",
    "没有构建",
    "未编译",
    "构建失败",
    "编译失败",
    "无法编译",
    "未运行构建",
    "build failed",
    "did not build",
    "didn't build",
    "haven't built",
    "failed to compile",
    "not built",
    "unable to build",
    "without building",
];

const FILE_EDIT_VERBS_ZH: &[&str] = &[
    "已修改",
    "已更新",
    "已编辑",
    "已写入",
    "已创建",
    "已修复",
    "修改了",
    "更新了",
    "编辑了",
    "写入了",
];

const FILE_EDIT_VERBS_EN: &[&str] = &[
    "modified",
    "updated",
    "edited",
    "wrote",
    "written",
    "patched",
    "created",
    "fixed",
];

const FILE_EDIT_NEGATIONS: &[&str] = &[
    "未修改",
    "没有修改",
    "尚未修改",
    "不修改",
    "未改动",
    "保持不变",
    "计划修改",
    "准备修改",
    "将修改",
    "did not modify",
    "didn't modify",
    "not modified",
    "haven't modified",
    "haven't edited",
    "did not edit",
    "unchanged",
    "untouched",
    "not touched",
    "will modify",
    "plan to modify",
    "plan to edit",
    "without modifying",
];

const KNOWN_CODE_EXTENSIONS: &[&str] = &[
    ".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".json", ".toml", ".md", ".css", ".scss",
    ".html", ".yml", ".yaml", ".py", ".go", ".java", ".c", ".h", ".cpp", ".hpp", ".sh", ".sql",
    ".txt",
];

/// Audits `reply_text` against `ledger` with `strict_grounding = false` (non-blocking warnings).
pub fn audit_completion_claims(
    reply_text: &str,
    ledger: &RunGroundingLedger,
) -> GroundingAuditResult {
    audit_completion_claims_with_mode(reply_text, ledger, false)
}

/// Audits `reply_text` against `ledger`, generating `strict_follow_up_prompt` when
/// `strict_grounding == true` and one or more unverified claims are detected.
pub fn audit_completion_claims_with_mode(
    reply_text: &str,
    ledger: &RunGroundingLedger,
    strict_grounding: bool,
) -> GroundingAuditResult {
    let mut claims: Vec<UngroundedClaim> = Vec::new();
    let trimmed = reply_text.trim();
    if trimmed.is_empty() {
        return GroundingAuditResult {
            passed: true,
            claims,
            grounding_warnings: Vec::new(),
            strict_follow_up_prompt: None,
        };
    }

    // 1. Check unverified test-pass claims
    if let Some(excerpt) = find_unnegated_claim(trimmed, TEST_PASS_PATTERNS, TEST_NEGATION_PATTERNS)
    {
        if !ledger.has_verified_test_run() {
            let warning = if ledger.has_failed_test_run() {
                format!(
                    "Ungrounded test claim (\"{excerpt}\"): the latest test command in this run failed (non-zero exit code); no passing test receipt exists."
                )
            } else {
                format!(
                    "Ungrounded test claim (\"{excerpt}\"): no test command exited with status 0 in this run."
                )
            };
            claims.push(UngroundedClaim {
                kind: GroundingClaimKind::TestPassed,
                excerpt,
                warning,
            });
        }
    }

    // 2. Check unverified build/check-success claims
    if let Some(excerpt) =
        find_unnegated_claim(trimmed, BUILD_SUCCESS_PATTERNS, BUILD_NEGATION_PATTERNS)
    {
        if !ledger.has_verified_build_or_check() {
            let warning = if ledger.has_failed_build_or_check() {
                format!(
                    "Ungrounded build/check claim (\"{excerpt}\"): build/check command failed (non-zero exit code) in this run."
                )
            } else {
                format!(
                    "Ungrounded build/check claim (\"{excerpt}\"): no build, typecheck, or lint command exited with status 0 in this run."
                )
            };
            claims.push(UngroundedClaim {
                kind: GroundingClaimKind::BuildSucceeded,
                excerpt,
                warning,
            });
        }
    }

    // 3. Check unverified file-edited claims referencing specific backticked file paths
    let claimed_files = extract_claimed_edited_files(trimmed);
    for file_path in claimed_files {
        if !ledger.has_edited(&file_path) {
            let warning = format!(
                "Ungrounded file-edit claim: reply asserts `{file_path}` was modified, but no `workspace_edit_file` or `workspace_write_file` receipt recorded an edit to `{file_path}` in this run."
            );
            claims.push(UngroundedClaim {
                kind: GroundingClaimKind::FileEdited,
                excerpt: file_path,
                warning,
            });
        }
    }

    let grounding_warnings: Vec<String> = claims.iter().map(|c| c.warning.clone()).collect();
    let passed = claims.is_empty();
    let strict_follow_up_prompt = if strict_grounding && !passed {
        Some(build_strict_verification_prompt(&grounding_warnings))
    } else {
        None
    };

    GroundingAuditResult {
        passed,
        claims,
        grounding_warnings,
        strict_follow_up_prompt,
    }
}

fn find_unnegated_claim(
    text: &str,
    positive_patterns: &[&str],
    negation_patterns: &[&str],
) -> Option<String> {
    let mut in_code_fence = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("```") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence || line.is_empty() {
            continue;
        }
        for clean in split_sentence_clauses(line) {
            if clean.is_empty() {
                continue;
            }
            let lower = clean.to_ascii_lowercase();
            if negation_patterns
                .iter()
                .any(|neg| contains_left_bounded_pattern(&lower, &neg.to_ascii_lowercase()))
            {
                continue;
            }
            for pat in positive_patterns {
                if contains_bounded_pattern(&lower, &pat.to_ascii_lowercase()) {
                    return Some((*pat).to_string());
                }
            }
        }
    }
    None
}

fn split_sentence_clauses(line: &str) -> Vec<&str> {
    let mut clauses = Vec::new();
    for part in line.split([';', '。', '；', '！', '？']) {
        let mut rest = part.trim();
        while !rest.is_empty() {
            let next_sep = [". ", "! ", "? "]
                .iter()
                .filter_map(|sep| rest.find(sep).map(|idx| (idx, sep.len())))
                .min_by_key(|(idx, _)| *idx);
            match next_sep {
                Some((idx, sep_len)) => {
                    let head = rest[..idx].trim();
                    if !head.is_empty() {
                        clauses.push(head);
                    }
                    rest = rest[idx + sep_len..].trim();
                }
                None => {
                    clauses.push(rest);
                    break;
                }
            }
        }
    }
    clauses
}

fn extract_claimed_edited_files(text: &str) -> Vec<String> {
    let mut claimed = Vec::new();
    let mut in_code_fence = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("```") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence || line.is_empty() || !line.contains('`') {
            continue;
        }
        for clean in split_sentence_clauses(line) {
            if clean.is_empty() || !clean.contains('`') {
                continue;
            }
            let lower = clean.to_ascii_lowercase();
            if FILE_EDIT_NEGATIONS
                .iter()
                .any(|neg| lower.contains(&neg.to_ascii_lowercase()))
            {
                continue;
            }
            let has_zh_verb = FILE_EDIT_VERBS_ZH.iter().any(|v| clean.contains(v));
            let has_en_verb = FILE_EDIT_VERBS_EN
                .iter()
                .any(|v| contains_ascii_word(&lower, v));
            if !has_zh_verb && !has_en_verb {
                continue;
            }
            for span in extract_backtick_spans(clean) {
                if looks_like_file_path(span) {
                    let norm = normalize_rel_string(span);
                    if !norm.is_empty() && !claimed.iter().any(|p| p == &norm) {
                        claimed.push(norm);
                    }
                }
            }
        }
    }
    claimed
}

fn contains_ascii_word(haystack_lower: &str, word: &str) -> bool {
    let bytes = haystack_lower.as_bytes();
    let wb = word.as_bytes();
    if wb.is_empty() || bytes.len() < wb.len() {
        return false;
    }
    for i in 0..=(bytes.len() - wb.len()) {
        if &bytes[i..i + wb.len()] == wb {
            let left_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let right_ok = i + wb.len() == bytes.len() || !bytes[i + wb.len()].is_ascii_alphanumeric();
            if left_ok && right_ok {
                return true;
            }
        }
    }
    false
}

fn extract_backtick_spans(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some((_, after_open)) = rest.split_once('`') {
        if let Some((inside, after_close)) = after_open.split_once('`') {
            let trimmed = inside.trim();
            if !trimmed.is_empty() {
                out.push(trimmed);
            }
            rest = after_close;
        } else {
            break;
        }
    }
    out
}

fn looks_like_file_path(token: &str) -> bool {
    if token.len() < 3 || token.len() > 200 || token.contains(char::is_whitespace) {
        return false;
    }
    if token.starts_with("http://") || token.starts_with("https://") {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    KNOWN_CODE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

fn build_strict_verification_prompt(warnings: &[String]) -> String {
    let bullets = warnings
        .iter()
        .enumerate()
        .map(|(i, w)| format!("{}. {w}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Strict Grounding Verification Required:\n\
         Your previous response contained claims that are not backed by tool receipts from this run:\n\
         {bullets}\n\n\
         Please either:\n\
         - Run the relevant workspace tools (`workspace_terminal_exec` / `workspace_edit_file` / `workspace_write_file`) now to obtain real exit-code-0 receipts, OR\n\
         - Revise your final response to explicitly state which checks or edits were NOT executed."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backtick_extractor_and_file_detector_ignore_urls_and_commands() {
        let spans = extract_backtick_spans("Updated `src/app.ts` and ran `cargo test` at `https://example.com/a.rs`.");
        assert_eq!(spans, vec!["src/app.ts", "cargo test", "https://example.com/a.rs"]);
        assert!(looks_like_file_path("src/app.ts"));
        assert!(!looks_like_file_path("cargo test"));
        assert!(!looks_like_file_path("https://example.com/a.rs"));
    }
}
