//! R10 Safe Selective Commit, Post-Commit File Verification, Diff Stat/Patch Collection,
//! and Git Push (`crates/drivers/src/workspace_git/commit.rs`).

use std::collections::BTreeSet;

use kernel::{AppError, AppResult, ErrorClass};

use crate::workspace_git::checkpoint::{
    assert_head_and_index_unchanged, capture_head_and_index_state, capture_working_tree_oid,
    TempIndexDir,
};
use crate::workspace_git::{
    is_safe_repo_relative_path, require_existing_dir, run_git, run_git_with_env,
    validate_git_branch_name,
};

const EMPTY_TREE_OID: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn validate_remote_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 120 || trimmed.starts_with('-') {
        return Err(AppError::InvalidInput(format!(
            "Invalid Git remote name: '{trimmed}'"
        )));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
    {
        return Err(AppError::InvalidInput(format!(
            "Git remote name contains disallowed characters: '{trimmed}'"
        )));
    }
    Ok(trimmed.to_string())
}

fn normalize_checked_files(files: &[String]) -> AppResult<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    for raw in files {
        let clean = kernel::normalize_path_separators(raw.trim());
        if !is_safe_repo_relative_path(&clean) {
            return Err(AppError::InvalidInput(format!(
                "Invalid or unsafe file path in commit selection: '{raw}'"
            )));
        }
        set.insert(clean);
    }
    Ok(set)
}

/// Collects `(diff_stat, diff_patch)` for the selected files (or entire working tree if empty)
/// against `HEAD` (or empty tree on unborn repos) using a temporary index so `.git/index` is untouched.
pub async fn git_diff_stat_and_patch_for_files(
    cwd: &str,
    files: &[String],
) -> AppResult<(String, String)> {
    let dir = require_existing_dir(cwd, "Commit diff cwd")?;
    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Err(AppError::InvalidInput(format!(
            "Directory is not a Git repository: {}",
            dir.display()
        )));
    }

    let (head_before, index_before) = capture_head_and_index_state(&dir).await?;
    let base_oid = match head_before.as_deref() {
        Some(h) => h.to_string(),
        None => EMPTY_TREE_OID.to_string(),
    };
    let wt_oid = capture_working_tree_oid(&dir, head_before.as_deref()).await?;

    let checked = normalize_checked_files(files)?;
    let pathspecs: Vec<String> = if checked.is_empty() {
        vec![".".to_string(), ":(exclude).worktrees".to_string()]
    } else {
        checked.into_iter().collect()
    };

    let mut stat_args: Vec<&str> = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--stat",
        &base_oid,
        &wt_oid,
        "--",
    ];
    let mut patch_args: Vec<&str> = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "-U3",
        &base_oid,
        &wt_oid,
        "--",
    ];
    for p in &pathspecs {
        stat_args.push(p.as_str());
        patch_args.push(p.as_str());
    }

    let (stat_res, patch_res) = tokio::join!(run_git(&dir, &stat_args), run_git(&dir, &patch_args));
    let (s_code, s_out, s_err) = stat_res?;
    if s_code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff --stat failed: {}", s_err.trim()),
        ));
    }
    let (p_code, p_out, p_err) = patch_res?;
    if p_code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff patch failed: {}", p_err.trim()),
        ));
    }

    assert_head_and_index_unchanged(
        &dir,
        head_before.as_deref(),
        index_before.as_deref(),
        "git_diff_stat_and_patch",
    )
    .await?;

    Ok((s_out, p_out))
}

/// Stages and commits ONLY `files` using an isolated temporary `GIT_INDEX_FILE` so unrelated
/// staged/unstaged user state is preserved cleanly. Verifies post-commit invariant via
/// `git diff-tree --no-commit-id --name-only -r --root -z HEAD` == `files`.
pub async fn git_commit(cwd: &str, message: &str, files: &[String]) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Git commit cwd")?;
    let clean_msg = message.trim();
    if clean_msg.is_empty() {
        return Err(AppError::InvalidInput(
            "Commit message cannot be empty".to_string(),
        ));
    }
    let checked_set = normalize_checked_files(files)?;
    if checked_set.is_empty() {
        return Err(AppError::InvalidInput(
            "Select at least one file to commit".to_string(),
        ));
    }

    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Err(AppError::InvalidInput(format!(
            "Directory is not a Git repository: {}",
            dir.display()
        )));
    }

    let (head_code, head_out, _head_err) =
        run_git(&dir, &["rev-parse", "--verify", "HEAD"]).await?;
    let head_sha = if head_code == 0 && !head_out.trim().is_empty() {
        Some(head_out.trim().to_string())
    } else {
        None
    };

    let tmp_dir = TempIndexDir::create("git-commit")?;
    let env_pair = [("GIT_INDEX_FILE", tmp_dir.index_os_str())];

    if let Some(ref h) = head_sha {
        let (rt_code, _, rt_err) = run_git_with_env(&dir, &["read-tree", h], &env_pair).await?;
        if rt_code != 0 {
            return Err(AppError::coded(
                "GIT-020",
                ErrorClass::Transient,
                format!("git read-tree HEAD failed before commit: {}", rt_err.trim()),
            ));
        }
    }

    let checked_vec: Vec<String> = checked_set.iter().cloned().collect();
    let mut add_args: Vec<&str> = vec!["add", "-A", "--"];
    for f in &checked_vec {
        add_args.push(f.as_str());
    }
    let (add_code, _, add_err) = run_git_with_env(&dir, &add_args, &env_pair).await?;
    if add_code != 0 {
        return Err(AppError::coded(
            "GIT-020",
            ErrorClass::UserFixable,
            format!(
                "Failed to stage selected files for commit: {}",
                add_err.trim()
            ),
        ));
    }

    let (tree_code, tree_out, tree_err) =
        run_git_with_env(&dir, &["write-tree"], &env_pair).await?;
    if tree_code != 0 {
        return Err(AppError::coded(
            "GIT-020",
            ErrorClass::Transient,
            format!("git write-tree failed for commit: {}", tree_err.trim()),
        ));
    }
    let tree_sha = tree_out.trim().to_string();

    if head_sha.is_some() {
        let (ht_code, ht_out, _) = run_git(&dir, &["rev-parse", "HEAD^{tree}"]).await?;
        if ht_code == 0 && ht_out.trim() == tree_sha {
            return Err(AppError::coded(
                "GIT-020",
                ErrorClass::UserFixable,
                "Selected files contain no changes compared to HEAD.".to_string(),
            ));
        }
    }

    let commit_args: Vec<&str> = match head_sha.as_deref() {
        Some(parent) => vec!["commit-tree", &tree_sha, "-p", parent, "-m", clean_msg],
        None => vec!["commit-tree", &tree_sha, "-m", clean_msg],
    };
    let (c_code, c_out, c_err) = run_git(&dir, &commit_args).await?;
    if c_code != 0 {
        return Err(AppError::coded(
            "GIT-021",
            ErrorClass::UserFixable,
            format!("git commit-tree failed: {}", c_err.trim()),
        ));
    }
    let new_commit_sha = c_out.trim().to_string();

    let update_args: Vec<&str> = match head_sha.as_deref() {
        Some(old_head) => vec!["update-ref", "HEAD", &new_commit_sha, old_head],
        None => vec!["update-ref", "HEAD", &new_commit_sha],
    };
    let (u_code, _, u_err) = run_git(&dir, &update_args).await?;
    if u_code != 0 {
        return Err(AppError::coded(
            "GIT-021",
            ErrorClass::Transient,
            format!("git update-ref HEAD failed after commit: {}", u_err.trim()),
        ));
    }

    // Synchronize ONLY the committed paths in the user's real `.git/index` so unrelated
    // staged changes in `.git/index` remain intact.
    let mut reset_args: Vec<&str> = vec!["reset", "--mixed", "HEAD", "--"];
    for f in &checked_vec {
        reset_args.push(f.as_str());
    }
    let (r_code, _, r_err) = run_git(&dir, &reset_args).await?;
    if r_code != 0 {
        tracing::warn!(
            module = "GIT",
            code = "GIT-021",
            error = %r_err.trim(),
            "Partial index sync after selective commit returned non-zero"
        );
    }

    // Post-commit invariant: committed file list in HEAD MUST exactly match checked files.
    let (dt_code, dt_out, dt_err) = run_git(
        &dir,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            "--root",
            "-z",
            "HEAD",
        ],
    )
    .await?;
    if dt_code != 0 {
        return Err(AppError::coded(
            "GIT-022",
            ErrorClass::Transient,
            format!(
                "Post-commit verification failed running git diff-tree: {}",
                dt_err.trim()
            ),
        ));
    }
    let committed_set: BTreeSet<String> = dt_out
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if committed_set != checked_set {
        return Err(AppError::coded(
            "GIT-022",
            ErrorClass::Transient,
            format!(
                "Committed file list mismatch (HEAD {}): expected {:?}, actual {:?}",
                &new_commit_sha[..new_commit_sha.len().min(10)],
                checked_set,
                committed_set
            ),
        ));
    }

    Ok(new_commit_sha)
}

/// Resolves and validates `(remote, branch)` for a Git push operation.
pub async fn resolve_push_target(
    cwd: &str,
    remote: Option<&str>,
    branch: Option<&str>,
) -> AppResult<(String, String)> {
    let dir = require_existing_dir(cwd, "Git push cwd")?;
    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Err(AppError::InvalidInput(format!(
            "Directory is not a Git repository: {}",
            dir.display()
        )));
    }

    let resolved_branch = match branch.map(str::trim).filter(|s| !s.is_empty()) {
        Some(explicit) => validate_git_branch_name(explicit)?,
        None => {
            let (sym_code, sym_out, sym_err) =
                run_git(&dir, &["symbolic-ref", "--short", "HEAD"]).await?;
            if sym_code != 0 || sym_out.trim().is_empty() {
                return Err(AppError::InvalidInput(format!(
                    "Cannot push from detached or unborn HEAD without an explicit branch ({})",
                    sym_err.trim()
                )));
            }
            validate_git_branch_name(sym_out.trim())?
        }
    };

    let resolved_remote = match remote.map(str::trim).filter(|s| !s.is_empty()) {
        Some(explicit) => validate_remote_name(explicit)?,
        None => {
            let key = format!("branch.{resolved_branch}.remote");
            let (cfg_code, cfg_out, _) = run_git(&dir, &["config", "--get", &key]).await?;
            if cfg_code == 0 && !cfg_out.trim().is_empty() {
                validate_remote_name(cfg_out.trim())?
            } else {
                let (rm_code, rm_out, _) = run_git(&dir, &["remote"]).await?;
                if rm_code != 0 {
                    return Err(AppError::InvalidInput(
                        "Unable to inspect configured Git remotes.".to_string(),
                    ));
                }
                let remotes: Vec<&str> = rm_out
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect();
                if remotes.iter().any(|r| *r == "origin") {
                    "origin".to_string()
                } else if let Some(first) = remotes.first() {
                    validate_remote_name(first)?
                } else {
                    return Err(AppError::InvalidInput(
                        "No Git remote configured for this repository.".to_string(),
                    ));
                }
            }
        }
    };

    Ok((resolved_remote, resolved_branch))
}

/// Pushes `branch` to `remote` via `git push -- <remote> <branch>` (NEVER tags).
pub async fn git_push(cwd: &str, remote: Option<&str>, branch: Option<&str>) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Git push cwd")?;
    let (target_remote, target_branch) = resolve_push_target(cwd, remote, branch).await?;
    let (code, stdout, stderr) =
        run_git(&dir, &["push", "--", &target_remote, &target_branch]).await?;
    if code != 0 {
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(AppError::coded(
            "GIT-023",
            ErrorClass::Transient,
            format!("git push to {target_remote}/{target_branch} failed: {detail}"),
        ));
    }
    Ok(format!(
        "Pushed branch '{target_branch}' to '{target_remote}'"
    ))
}
