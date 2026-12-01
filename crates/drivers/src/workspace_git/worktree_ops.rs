//! R2 per-sub-run Git worktree merge, removal, and startup orphan cleanup
//! (`crates/drivers/src/workspace_git/worktree_ops.rs`).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use kernel::{AppError, AppResult, ErrorClass, WorktreeMergeOutcome};

use crate::terminal::strip_verbatim_prefix;
use crate::workspace_git::{
    require_existing_dir, resolve_git_binary, run_git, run_git_with_env,
    sanitize_worktree_dir_name, validate_git_branch_name, validate_snapshot_ref,
};

fn noexp_git_author_env() -> [(&'static str, &'static OsStr); 4] {
    [
        ("GIT_AUTHOR_NAME", OsStr::new("noexp")),
        ("GIT_AUTHOR_EMAIL", OsStr::new("subrun@noexp.local")),
        ("GIT_COMMITTER_NAME", OsStr::new("noexp")),
        ("GIT_COMMITTER_EMAIL", OsStr::new("subrun@noexp.local")),
    ]
}

/// Unified Git worktree creation shared by both manual UI worktrees (`parent_dir = None` ->
/// `<root>/.worktrees/<sanitized_branch>`) and R2 sub-run worktrees (`parent_dir = Some(<data_dir>/worktrees)`
/// with branch `noexp/<run_id>` -> `<data_dir>/worktrees/<run_id>` per U11).
pub async fn create_worktree_in(
    root_path: &str,
    branch_name: &str,
    parent_dir: Option<&str>,
    base_ref: Option<&str>,
) -> AppResult<(String, String)> {
    let root_dir = require_existing_dir(root_path, "Workspace root")?;
    let branch = validate_git_branch_name(branch_name)?;

    let start_point = match base_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_ref) => validate_snapshot_ref(raw_ref)?,
        None => "HEAD".to_string(),
    };
    let verify_spec = format!("{start_point}^{{commit}}");
    let (head_code, _, head_err) = run_git(&root_dir, &["rev-parse", "--verify", &verify_spec]).await?;
    if head_code != 0 {
        return Err(AppError::InvalidInput(format!(
            "Workspace must be an initialized Git repository with valid base ref '{start_point}': {}",
            head_err.trim()
        )));
    }

    let (wt_parent, dir_leaf) = match parent_dir.map(strip_verbatim_prefix).filter(|s| !s.is_empty()) {
        Some(custom_parent) => {
            let leaf_raw = match branch.strip_prefix("noexp/") {
                Some(rest) if !rest.is_empty() => rest,
                Some(_) | None => branch.as_str(),
            };
            (PathBuf::from(custom_parent), sanitize_worktree_dir_name(leaf_raw))
        }
        None => (root_dir.join(".worktrees"), sanitize_worktree_dir_name(&branch)),
    };

    fs::create_dir_all(&wt_parent).map_err(|err| {
        AppError::coded(
            "GIT-005",
            ErrorClass::UserFixable,
            format!("Failed to create worktree parent directory '{}': {err}", wt_parent.display()),
        )
    })?;

    let wt_path = wt_parent.join(&dir_leaf);
    if wt_path.exists() {
        return Err(AppError::InvalidInput(format!(
            "Worktree directory already exists: {}",
            wt_path.display()
        )));
    }

    let full_ref = format!("refs/heads/{branch}");
    let (ref_code, _, _) =
        run_git(&root_dir, &["show-ref", "--verify", "--quiet", &full_ref]).await?;
    let wt_path_str = strip_verbatim_prefix(&wt_path.to_string_lossy());

    let (add_code, _, add_err) = if ref_code == 0 {
        run_git(&root_dir, &["worktree", "add", "--", &wt_path_str, &branch]).await?
    } else {
        run_git(
            &root_dir,
            &["worktree", "add", "-b", &branch, "--", &wt_path_str, &start_point],
        )
        .await?
    };

    if add_code != 0 {
        return Err(AppError::coded(
            "GIT-006",
            ErrorClass::UserFixable,
            format!("git worktree add failed: {}", add_err.trim()),
        ));
    }

    let resolved_path = match wt_path.canonicalize() {
        Ok(p) => strip_verbatim_prefix(&p.to_string_lossy()),
        Err(_) => wt_path_str,
    };

    Ok((resolved_path, branch))
}

/// Finds the checkout path of an active worktree currently on `refs/heads/<branch>`.
async fn find_worktree_path_for_branch(root_dir: &Path, branch: &str) -> AppResult<Option<PathBuf>> {
    let (code, stdout, _) = run_git(root_dir, &["worktree", "list", "--porcelain"]).await?;
    if code != 0 {
        return Ok(None);
    }
    let target_ref = format!("branch refs/heads/{branch}");
    let mut current_path: Option<PathBuf> = None;
    for line in stdout.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            current_path = Some(PathBuf::from(strip_verbatim_prefix(p.trim())));
        } else if line.trim() == target_ref {
            return Ok(current_path);
        } else if line.trim().is_empty() {
            current_path = None;
        }
    }
    Ok(None)
}

/// Stages and commits any uncommitted sub-run edits inside its isolated worktree so the branch
/// contains the full change set before merging back into the parent workspace.
async fn commit_dirty_worktree_changes(wt_dir: &Path, branch: &str) -> AppResult<()> {
    let (st_code, st_out, st_err) = run_git(
        wt_dir,
        &["status", "--porcelain=v1", "-uall", "--", ".", ":(exclude).worktrees"],
    )
    .await?;
    if st_code != 0 {
        return Err(AppError::coded(
            "GIT-013",
            ErrorClass::Transient,
            format!("git status in worktree failed: {}", st_err.trim()),
        ));
    }
    if st_out.trim().is_empty() {
        return Ok(());
    }
    let (add_code, _, add_err) =
        run_git(wt_dir, &["add", "-A", "--", ".", ":(exclude).worktrees"]).await?;
    if add_code != 0 {
        return Err(AppError::coded(
            "GIT-013",
            ErrorClass::Transient,
            format!("git add in worktree failed: {}", add_err.trim()),
        ));
    }
    let msg = format!("noexp sub-run edits on {branch}");
    let (ci_code, _, ci_err) =
        run_git_with_env(wt_dir, &["commit", "-m", &msg], &noexp_git_author_env()).await?;
    if ci_code != 0 {
        return Err(AppError::coded(
            "GIT-013",
            ErrorClass::Transient,
            format!("git commit in worktree failed: {}", ci_err.trim()),
        ));
    }
    Ok(())
}

/// Merges a sub-run worktree branch back into `root_path` (fast-forward first, then 3-way merge).
/// On conflict, aborts the merge cleanly and returns `WorktreeMergeOutcome::Conflict { files }`
/// verbatim without auto-resolving (R2).
pub async fn merge_worktree_branch(
    root_path: &str,
    branch_name: &str,
) -> AppResult<WorktreeMergeOutcome> {
    let root_dir = require_existing_dir(root_path, "Workspace root")?;
    let branch = validate_git_branch_name(branch_name)?;

    if let Some(wt_dir) = find_worktree_path_for_branch(&root_dir, &branch).await? {
        if wt_dir.is_dir() {
            commit_dirty_worktree_changes(&wt_dir, &branch).await?;
        }
    }

    let range = format!("HEAD..{branch}");
    let (log_code, log_out, log_err) = run_git(
        &root_dir,
        &["log", "--reverse", "--format=%H\t%ae\t%s", &range],
    )
    .await?;
    if log_code != 0 {
        return Ok(WorktreeMergeOutcome::Failed {
            reason: format!("git log failed for '{branch}': {}", log_err.trim()),
        });
    }
    let commits: Vec<(&str, &str, &str)> = log_out
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let sha = parts.next()?.trim();
            let email = parts.next()?.trim();
            let subj = parts.next()?.trim();
            if sha.is_empty() {
                None
            } else {
                Some((sha, email, subj))
            }
        })
        .collect();
    if commits.is_empty() {
        return Ok(WorktreeMergeOutcome::Merged);
    }

    // U16: When the sub-run branched off a parent checkpoint snapshot (dirty parent working tree),
    // cherry-pick ONLY the sub-run's own commits above the checkpoint so parent's uncommitted/untracked
    // files are preserved without colliding with the checkpoint commit tree.
    let starts_with_checkpoint = commits.first().is_some_and(|(_, email, subj)| {
        *email == "checkpoint@noexp.local" && subj.starts_with("noexp checkpoint:")
    });
    if starts_with_checkpoint {
        let sub_commits: Vec<&str> = commits.iter().skip(1).map(|(sha, _, _)| *sha).collect();
        if sub_commits.is_empty() {
            return Ok(WorktreeMergeOutcome::Merged);
        }
        let mut cp_args = vec!["cherry-pick"];
        cp_args.extend(sub_commits.iter().copied());
        let (cp_code, cp_out, cp_err) =
            run_git_with_env(&root_dir, &cp_args, &noexp_git_author_env()).await?;
        if cp_code == 0 {
            return Ok(WorktreeMergeOutcome::Merged);
        }
        let (_, diff_u_out, _) =
            run_git(&root_dir, &["diff", "--name-only", "--diff-filter=U"]).await?;
        let mut conflict_files: Vec<String> = diff_u_out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(ToString::to_string)
            .collect();
        conflict_files.sort();
        conflict_files.dedup();
        let (abort_code, _, abort_err) = run_git(&root_dir, &["cherry-pick", "--abort"]).await?;
        if abort_code != 0 {
            tracing::warn!(
                module = "GIT",
                code = "GIT-014",
                branch = %branch,
                error = %abort_err.trim(),
                "git cherry-pick --abort returned non-zero after conflict/failure"
            );
        }
        if !conflict_files.is_empty() {
            return Ok(WorktreeMergeOutcome::Conflict {
                files: conflict_files,
            });
        }
        let detail = if !cp_err.trim().is_empty() {
            cp_err.trim().to_string()
        } else if !cp_out.trim().is_empty() {
            cp_out.trim().to_string()
        } else {
            format!("git cherry-pick failed with exit code {cp_code}")
        };
        return Ok(WorktreeMergeOutcome::Failed { reason: detail });
    }

    // 1. Try fast-forward first.
    let (ff_code, _, _) = run_git(&root_dir, &["merge", "--ff-only", "--", &branch]).await?;
    if ff_code == 0 {
        return Ok(WorktreeMergeOutcome::Merged);
    }

    // 2. Fall back to standard 3-way merge.
    let (m_code, m_out, m_err) = run_git_with_env(
        &root_dir,
        &["merge", "--no-edit", "--", &branch],
        &noexp_git_author_env(),
    )
    .await?;
    if m_code == 0 {
        return Ok(WorktreeMergeOutcome::Merged);
    }

    // 3. Collect unmerged conflict files verbatim, then abort so parent worktree stays clean.
    let (_, diff_u_out, _) =
        run_git(&root_dir, &["diff", "--name-only", "--diff-filter=U"]).await?;
    let mut conflict_files: Vec<String> = diff_u_out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToString::to_string)
        .collect();
    conflict_files.sort();
    conflict_files.dedup();

    let (abort_code, _, abort_err) = run_git(&root_dir, &["merge", "--abort"]).await?;
    if abort_code != 0 {
        tracing::warn!(
            module = "GIT",
            code = "GIT-014",
            branch = %branch,
            error = %abort_err.trim(),
            "git merge --abort returned non-zero after merge failure"
        );
    }

    if !conflict_files.is_empty() {
        return Ok(WorktreeMergeOutcome::Conflict {
            files: conflict_files,
        });
    }

    let detail = if !m_err.trim().is_empty() {
        m_err.trim().to_string()
    } else if !m_out.trim().is_empty() {
        m_out.trim().to_string()
    } else {
        format!("git merge failed with exit code {m_code}")
    };
    Ok(WorktreeMergeOutcome::Failed { reason: detail })
}

/// Removes a Git worktree and optionally deletes its associated branch (R2).
pub async fn remove_worktree(
    root_path: &str,
    worktree_path: &str,
    branch_name: Option<&str>,
) -> AppResult<()> {
    let root_dir = require_existing_dir(root_path, "Workspace root")?;
    let clean_wt = strip_verbatim_prefix(worktree_path);
    if !clean_wt.is_empty() {
        let (rm_code, _, rm_err) =
            run_git(&root_dir, &["worktree", "remove", "--force", "--", &clean_wt]).await?;
        if rm_code != 0 {
            let wt_p = Path::new(&clean_wt);
            if wt_p.exists() {
                if let Err(fs_err) = fs::remove_dir_all(wt_p) {
                    return Err(AppError::coded(
                        "GIT-015",
                        ErrorClass::Transient,
                        format!(
                            "Failed removing worktree '{}': git={}, fs={fs_err}",
                            clean_wt,
                            rm_err.trim()
                        ),
                    ));
                }
            }
            if let Err(prune_err) = run_git(&root_dir, &["worktree", "prune"]).await {
                tracing::debug!(module = "GIT", error = %prune_err, "git worktree prune failed after fallback removal");
            }
        }
    }

    if let Some(raw_branch) = branch_name.map(str::trim).filter(|s| !s.is_empty()) {
        let branch = validate_git_branch_name(raw_branch)?;
        let full_ref = format!("refs/heads/{branch}");
        let (exists_code, _, _) =
            run_git(&root_dir, &["show-ref", "--verify", "--quiet", &full_ref]).await?;
        if exists_code == 0 {
            let (del_code, _, del_err) = run_git(&root_dir, &["branch", "-D", "--", &branch]).await?;
            if del_code != 0 {
                return Err(AppError::coded(
                    "GIT-016",
                    ErrorClass::Transient,
                    format!("Failed deleting worktree branch '{branch}': {}", del_err.trim()),
                ));
            }
        }
    }
    Ok(())
}

fn parse_parent_repo_from_worktree_dot_git(wt_dir: &Path) -> Option<PathBuf> {
    let dot_git = wt_dir.join(".git");
    let content = match fs::read_to_string(&dot_git) {
        Ok(c) => c,
        Err(_) => return None,
    };
    let gitdir_raw = content
        .lines()
        .find_map(|line| line.trim().strip_prefix("gitdir:"))?
        .trim();
    let gitdir = PathBuf::from(strip_verbatim_prefix(gitdir_raw));
    // Expected layout: `<repo>/.git/worktrees/<name>`
    let worktrees_parent = gitdir.parent()?;
    if worktrees_parent.file_name().and_then(OsStr::to_str) != Some("worktrees") {
        return None;
    }
    let dot_git_dir = worktrees_parent.parent()?;
    dot_git_dir.parent().map(Path::to_path_buf)
}

/// Synchronous startup orphan worktree cleaner used at `AppContext` boot (R2 + R5).
/// Removes any lingering `<data_dir>/worktrees/*` left behind by crashed sub-runs.
pub fn cleanup_orphaned_worktrees_sync(data_dir: &Path) -> usize {
    let worktrees_dir = data_dir.join("worktrees");
    if !worktrees_dir.is_dir() {
        return 0;
    }
    let entries = match fs::read_dir(&worktrees_dir) {
        Ok(rd) => rd,
        Err(err) => {
            tracing::warn!(
                module = "GIT",
                code = "WKS-040",
                dir = %worktrees_dir.display(),
                error = %err,
                "Failed scanning data_dir/worktrees during startup cleanup"
            );
            return 0;
        }
    };

    let git_bin = resolve_git_binary();
    let mut cleaned = 0usize;
    for entry_res in entries {
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        let candidate_branch = format!("noexp/{dir_name}");
        let parent_repo = parse_parent_repo_from_worktree_dot_git(&path);
        let wt_str = strip_verbatim_prefix(&path.to_string_lossy());

        if let Some(ref repo) = parent_repo {
            if repo.is_dir() {
                let _rm = StdCommand::new(&git_bin)
                    .args(["worktree", "remove", "--force", "--", &wt_str])
                    .current_dir(repo)
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .output();
                let _prune = StdCommand::new(&git_bin)
                    .args(["worktree", "prune"])
                    .current_dir(repo)
                    .env("GIT_TERMINAL_PROMPT", "0")
                    .output();
                if validate_git_branch_name(&candidate_branch).is_ok() {
                    let _del = StdCommand::new(&git_bin)
                        .args(["branch", "-D", "--", &candidate_branch])
                        .current_dir(repo)
                        .env("GIT_TERMINAL_PROMPT", "0")
                        .output();
                }
            }
        }

        if path.exists() {
            if let Err(err) = fs::remove_dir_all(&path) {
                tracing::warn!(
                    module = "GIT",
                    code = "WKS-040",
                    path = %path.display(),
                    error = %err,
                    "Failed removing orphaned worktree directory on startup"
                );
                continue;
            }
        }
        tracing::info!(
            module = "GIT",
            code = "WKS-040",
            worktree = %path.display(),
            branch = %candidate_branch,
            "Cleaned orphaned sub-run worktree on startup (R2/R5)"
        );
        cleaned += 1;
    }
    cleaned
}
