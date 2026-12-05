//! 职责：对真实 Git 差异逐块暂存或拒绝，保留其余块与用户索引。
//! 边界与依赖：复用 Git 参数验证、统一进程边界和结构化差异解析器。
//! 核心不变量：只接受当前差异中完全匹配的块；路径不能越界；冲突原样报错，不扩大修改范围。

use std::path::Path;
use std::time::Duration;

use kernel::{AppError, AppResult, DiffHunk, HunkDecision};

use super::{
    diff::parse_unified_diff, is_safe_repo_relative_path, require_existing_dir, resolve_git_binary,
    run_git, validate_snapshot_ref,
};
use crate::process::{self, ProcessSpec, RunLimits};

pub async fn review_hunk(
    cwd: &str,
    path: &str,
    base: &str,
    target: Option<&str>,
    requested: &DiffHunk,
    decision: HunkDecision,
) -> AppResult<String> {
    if !is_safe_repo_relative_path(path)
        || path.split('/').any(|p| p == ".git" || p == ".worktrees")
    {
        return Err(AppError::InvalidInput("Unsafe review path".into()));
    }
    let dir = require_existing_dir(cwd, "Review hunk cwd")?;
    let base = validate_snapshot_ref(base)?;
    let target = target.map(validate_snapshot_ref).transpose()?;
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-color",
        "--find-renames",
        "-U3",
        &base,
    ];
    if let Some(target) = &target {
        args.push(target);
    }
    args.extend(["--", ".", ":(exclude).worktrees"]);
    let (code, mut patch, error) = run_git(&dir, &args).await?;
    if code != 0 {
        return Err(AppError::InvalidInput(format!("Cannot read hunk: {error}")));
    }
    if !parse_unified_diff(&patch)
        .iter()
        .any(|file| file.path == path)
        && target.is_none()
        && dir.join(path).is_file()
    {
        let (code, untracked, error) = run_git(
            &dir,
            &["ls-files", "--others", "--exclude-standard", "--", path],
        )
        .await?;
        if code != 0 {
            return Err(AppError::InvalidInput(error));
        }
        if !untracked.is_empty() {
            let (code, raw, error) = run_git(
                &dir,
                &[
                    "diff",
                    "--no-index",
                    "--no-ext-diff",
                    "--no-color",
                    "-U3",
                    "--",
                    "/dev/null",
                    path,
                ],
            )
            .await?;
            if code != 1 {
                return Err(AppError::InvalidInput(format!(
                    "Cannot read new file hunk: {error}"
                )));
            }
            patch = raw;
        }
    }
    let mut selected = select_hunk(&patch, path, requested)?;
    if decision == HunkDecision::Reject
        && selected.lines().any(|line| line.starts_with("rename to "))
    {
        selected = keep_renamed_path(&selected)?;
    }
    let action = match decision {
        HunkDecision::Accept => "--cached",
        HunkDecision::Reject => "--reverse",
    };
    apply(&dir, action, &selected, true).await?;
    apply(&dir, action, &selected, false).await?;
    Ok(match decision {
        HunkDecision::Accept => "Hunk accepted and staged",
        HunkDecision::Reject => "Hunk rejected",
    }
    .into())
}

fn select_hunk(patch: &str, path: &str, requested: &DiffHunk) -> AppResult<String> {
    let mut header = String::new();
    let mut hunk = String::new();
    let mut candidates = Vec::new();
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if !hunk.is_empty() {
                candidates.push(format!("{header}{hunk}"));
            }
            header = line.into();
            hunk.clear();
        } else if line.starts_with("@@ ") {
            if !hunk.is_empty() {
                candidates.push(format!("{header}{hunk}"));
            }
            hunk = line.into();
        } else if hunk.is_empty() {
            header.push_str(line);
        } else {
            hunk.push_str(line);
        }
    }
    if !hunk.is_empty() {
        candidates.push(format!("{header}{hunk}"));
    }
    candidates
        .into_iter()
        .find(|candidate| {
            parse_unified_diff(candidate)
                .iter()
                .any(|file| file.path == path && file.hunks.as_slice() == [requested.clone()])
        })
        .ok_or_else(|| {
            AppError::InvalidInput(
                "The selected hunk changed. Refresh the review before applying it.".into(),
            )
        })
}

fn keep_renamed_path(patch: &str) -> AppResult<String> {
    let new = patch
        .lines()
        .find_map(|line| line.strip_prefix("+++ "))
        .ok_or_else(|| AppError::InvalidInput("Renamed hunk has no destination".into()))?;
    let old = if let Some(path) = new.strip_prefix("b/") {
        format!("a/{path}")
    } else if let Some(path) = new.strip_prefix("\"b/") {
        format!("\"a/{path}")
    } else {
        return Err(AppError::InvalidInput(
            "Unsupported renamed hunk path".into(),
        ));
    };
    let mut output = format!("diff --git {old} {new}\n--- {old}\n+++ {new}\n");
    let hunk_start = patch
        .find("\n@@ ")
        .ok_or_else(|| AppError::InvalidInput("Renamed diff has no text hunk".into()))?;
    output.push_str(&patch[hunk_start + 1..]);
    Ok(output)
}

async fn apply(dir: &Path, action: &str, patch: &str, check: bool) -> AppResult<()> {
    let mut args = vec!["apply", action, "--whitespace=nowarn"];
    if check {
        args.push("--check");
    }
    args.push("-");
    let output = process::output(
        ProcessSpec::new(resolve_git_binary())
            .current_dir(dir)
            .args(&args)
            .stdin_bytes(patch.as_bytes())
            .env("GIT_TERMINAL_PROMPT", "0"),
        RunLimits::new(Some(Duration::from_secs(30))),
    )
    .await
    .map_err(|err| AppError::Internal(format!("Git hunk operation failed: {err}")))?;
    if !output.status.success() {
        return Err(AppError::InvalidInput(format!(
            "The hunk conflicts with the current file or staged changes: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}
