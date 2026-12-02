//! R4 Structured Git Diff computation (`crates/drivers/src/workspace_git/diff.rs`).
//!
//! Computes structured diffs (`StructuredDiff -> DiffFile -> DiffHunk -> DiffLine`) directly
//! from Git using an isolated temporary `GIT_INDEX_FILE` when comparing against the current
//! working tree so tracked edits, staged changes, deletions, renames, AND untracked files are
//! all represented accurately without mutating `HEAD` or user `.git/index`.

use kernel::{AppError, AppResult, DiffFile, DiffHunk, DiffLine, ErrorClass, StructuredDiff};

use crate::workspace_git::checkpoint::{
    assert_head_and_index_unchanged, capture_head_and_index_state, capture_working_tree_oid,
};
use crate::workspace_git::{require_existing_dir, run_git, validate_snapshot_ref};

const EMPTY_TREE_OID: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const MAX_STRUCTURED_DIFF_BYTES: usize = 1024 * 1024;
const MAX_DIFF_FILES: usize = 200;

/// Computes a structured diff between `from_ref` (default `HEAD`, or empty tree for unborn repos)
/// and `to_ref` (default current working tree captured via temporary index).
pub async fn structured_diff(
    cwd: &str,
    from_ref: Option<&str>,
    to_ref: Option<&str>,
    scope: &str,
) -> AppResult<StructuredDiff> {
    let dir = require_existing_dir(cwd, "Structured diff cwd")?;
    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Ok(StructuredDiff {
            scope: scope.to_string(),
            is_git_repo: false,
            base_ref: None,
            head_ref: None,
            notice: Some("This workspace is not a Git repository.".to_string()),
            files: Vec::new(),
        });
    }

    let (head_before, index_before) = capture_head_and_index_state(&dir).await?;
    let is_unborn = head_before.is_none();

    let base_oid = match from_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_ref) => {
            let clean = validate_snapshot_ref(raw_ref)?;
            let (code, out, err) = run_git(
                &dir,
                &["rev-parse", "--verify", &format!("{clean}^{{tree}}")],
            )
            .await?;
            if code != 0 {
                return Err(AppError::NotFound(format!(
                    "Base diff ref not found: {clean} ({})",
                    err.trim()
                )));
            }
            out.trim().to_string()
        }
        None => match head_before.as_deref() {
            Some(head) => head.to_string(),
            None => EMPTY_TREE_OID.to_string(),
        },
    };

    let (target_oid, head_label) = match to_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_ref) => {
            let clean = validate_snapshot_ref(raw_ref)?;
            let (code, out, err) = run_git(
                &dir,
                &["rev-parse", "--verify", &format!("{clean}^{{tree}}")],
            )
            .await?;
            if code != 0 {
                return Err(AppError::NotFound(format!(
                    "Target diff ref not found: {clean} ({})",
                    err.trim()
                )));
            }
            (out.trim().to_string(), Some(clean))
        }
        None => {
            let wt_tree = capture_working_tree_oid(&dir, head_before.as_deref()).await?;
            (wt_tree, Some("working-tree".to_string()))
        }
    };

    let (diff_code, mut diff_out, diff_err) = run_git(
        &dir,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--find-renames",
            "-U3",
            &base_oid,
            &target_oid,
            "--",
            ".",
            ":(exclude).worktrees",
        ],
    )
    .await?;
    if diff_code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff failed: {}", diff_err.trim()),
        ));
    }

    assert_head_and_index_unchanged(
        &dir,
        head_before.as_deref(),
        index_before.as_deref(),
        "structured_diff",
    )
    .await?;

    let mut notice: Option<String> = if is_unborn {
        Some("Empty Git repository (no commits yet); showing working tree files.".to_string())
    } else {
        None
    };

    if diff_out.len() > MAX_STRUCTURED_DIFF_BYTES {
        let mut cut = MAX_STRUCTURED_DIFF_BYTES;
        while cut > 0 && !diff_out.is_char_boundary(cut) {
            cut -= 1;
        }
        diff_out.truncate(cut);
        notice = Some("Diff output exceeded 1 MiB and was truncated for display.".to_string());
    }

    let mut files = parse_unified_diff(&diff_out);
    if files.len() > MAX_DIFF_FILES {
        files.truncate(MAX_DIFF_FILES);
        notice = Some(format!("Showing first {MAX_DIFF_FILES} changed files."));
    }

    Ok(StructuredDiff {
        scope: scope.to_string(),
        is_git_repo: true,
        base_ref: Some(base_oid),
        head_ref: head_label,
        notice,
        files,
    })
}

fn unquote_git_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        let inner = &trimmed[1..trimmed.len() - 1];
        inner
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
            .replace("\\t", "\t")
    } else {
        trimmed.to_string()
    }
}

fn parse_diff_git_header_paths(line: &str) -> (String, String) {
    let rest = match line.strip_prefix("diff --git ") {
        Some(r) => r.trim(),
        None => return (String::new(), String::new()),
    };
    if let Some((left, right)) = rest.split_once(" b/") {
        let old_p = match left.strip_prefix("a/") {
            Some(s) => s,
            None => left,
        };
        return (unquote_git_path(old_p), unquote_git_path(right));
    }
    let mut parts = rest.split_whitespace();
    let old_raw = match parts.next() {
        Some(s) => s,
        None => "",
    };
    let new_raw = match parts.next() {
        Some(s) => s,
        None => old_raw,
    };
    let old_clean = match unquote_git_path(old_raw).strip_prefix("a/") {
        Some(s) => s.to_string(),
        None => unquote_git_path(old_raw),
    };
    let new_clean = match unquote_git_path(new_raw).strip_prefix("b/") {
        Some(s) => s.to_string(),
        None => unquote_git_path(new_raw),
    };
    (old_clean, new_clean)
}

fn parse_hunk_starts(header: &str) -> (u32, u32) {
    // Format: @@ -old_start[,old_count] +new_start[,new_count] @@ ...
    let mut old_start: u32 = 1;
    let mut new_start: u32 = 1;
    for tok in header.split_whitespace() {
        if let Some(rest) = tok.strip_prefix('-') {
            let num_str = match rest.split_once(',') {
                Some((n, _)) => n,
                None => rest,
            };
            if let Ok(parsed) = num_str.parse::<u32>() {
                old_start = parsed;
            }
        } else if let Some(rest) = tok.strip_prefix('+') {
            let num_str = match rest.split_once(',') {
                Some((n, _)) => n,
                None => rest,
            };
            if let Ok(parsed) = num_str.parse::<u32>() {
                new_start = parsed;
            }
        }
    }
    (old_start, new_start)
}

pub(crate) fn parse_unified_diff(raw: &str) -> Vec<DiffFile> {
    let mut files: Vec<DiffFile> = Vec::new();
    let mut current_file: Option<DiffFile> = None;
    let mut current_hunk: Option<DiffHunk> = None;
    let mut old_line: u32 = 1;
    let mut new_line: u32 = 1;

    let flush_hunk = |file_opt: &mut Option<DiffFile>, hunk_opt: &mut Option<DiffHunk>| {
        if let Some(hunk) = hunk_opt.take() {
            if let Some(ref mut file) = file_opt {
                file.hunks.push(hunk);
            }
        }
    };
    let flush_file = |files_vec: &mut Vec<DiffFile>,
                      file_opt: &mut Option<DiffFile>,
                      hunk_opt: &mut Option<DiffHunk>| {
        flush_hunk(file_opt, hunk_opt);
        if let Some(file) = file_opt.take() {
            files_vec.push(file);
        }
    };

    for line in raw.lines() {
        if line.starts_with("diff --git ") {
            flush_file(&mut files, &mut current_file, &mut current_hunk);
            let (_old_path, new_path) = parse_diff_git_header_paths(line);
            current_file = Some(DiffFile {
                path: new_path,
                status: "modified".to_string(),
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
            });
            continue;
        }

        let Some(ref mut file) = current_file else {
            continue;
        };

        if current_hunk.is_none() {
            if line.starts_with("new file mode ") {
                file.status = "added".to_string();
                continue;
            }
            if line.starts_with("deleted file mode ") {
                file.status = "deleted".to_string();
                continue;
            }
            if let Some(to_path) = line.strip_prefix("rename to ") {
                file.status = "renamed".to_string();
                file.path = unquote_git_path(to_path);
                continue;
            }
            if let Some(after_plus) = line.strip_prefix("+++ ") {
                let p = unquote_git_path(after_plus);
                if p != "/dev/null" {
                    file.path = match p.strip_prefix("b/") {
                        Some(stripped) => stripped.to_string(),
                        None => p,
                    };
                }
                continue;
            }
            if let Some(after_minus) = line.strip_prefix("--- ") {
                let p = unquote_git_path(after_minus);
                if file.status == "deleted" && p != "/dev/null" {
                    file.path = match p.strip_prefix("a/") {
                        Some(stripped) => stripped.to_string(),
                        None => p,
                    };
                }
                continue;
            }
        }

        if line.starts_with("@@ ") {
            flush_hunk(&mut current_file, &mut current_hunk);
            let (o_start, n_start) = parse_hunk_starts(line);
            old_line = o_start;
            new_line = n_start;
            current_hunk = Some(DiffHunk {
                header: line.to_string(),
                lines: Vec::new(),
            });
            continue;
        }

        if let Some(ref mut hunk) = current_hunk {
            if let Some(text) = line.strip_prefix('+') {
                if let Some(ref mut f) = current_file {
                    f.additions = f.additions.saturating_add(1);
                }
                hunk.lines.push(DiffLine {
                    kind: "add".to_string(),
                    old_line: None,
                    new_line: Some(new_line),
                    text: text.to_string(),
                });
                new_line = new_line.saturating_add(1);
            } else if let Some(text) = line.strip_prefix('-') {
                if let Some(ref mut f) = current_file {
                    f.deletions = f.deletions.saturating_add(1);
                }
                hunk.lines.push(DiffLine {
                    kind: "del".to_string(),
                    old_line: Some(old_line),
                    new_line: None,
                    text: text.to_string(),
                });
                old_line = old_line.saturating_add(1);
            } else if let Some(text) = line.strip_prefix(' ') {
                hunk.lines.push(DiffLine {
                    kind: "context".to_string(),
                    old_line: Some(old_line),
                    new_line: Some(new_line),
                    text: text.to_string(),
                });
                old_line = old_line.saturating_add(1);
                new_line = new_line.saturating_add(1);
            } else if line.starts_with('\\') {
                // "\ No newline at end of file" marker — ignore as line content.
            }
        }
    }

    flush_file(&mut files, &mut current_file, &mut current_hunk);
    files
}
