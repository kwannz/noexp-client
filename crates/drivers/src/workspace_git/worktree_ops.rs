//! R2 per-sub-run Git worktree merge, removal, and startup orphan cleanup
//! (`crates/drivers/src/workspace_git/worktree_ops.rs`).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult, ErrorClass, WorktreeCleanupStep, WorktreeMergeOutcome};

use crate::process::{self, ProcessSpec};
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
    let (head_code, _, head_err) =
        run_git(&root_dir, &["rev-parse", "--verify", &verify_spec]).await?;
    if head_code != 0 {
        return Err(AppError::InvalidInput(format!(
            "Workspace must be an initialized Git repository with valid base ref '{start_point}': {}",
            head_err.trim()
        )));
    }

    let (wt_parent, dir_leaf) = match parent_dir
        .map(strip_verbatim_prefix)
        .filter(|s| !s.is_empty())
    {
        Some(custom_parent) => {
            let leaf_raw = match branch.strip_prefix("noexp/") {
                Some(rest) if !rest.is_empty() => rest,
                Some(_) | None => branch.as_str(),
            };
            (
                PathBuf::from(custom_parent),
                sanitize_worktree_dir_name(leaf_raw),
            )
        }
        None => (
            root_dir.join(".worktrees"),
            sanitize_worktree_dir_name(&branch),
        ),
    };

    fs::create_dir_all(&wt_parent).map_err(|err| {
        AppError::coded(
            "GIT-005",
            ErrorClass::UserFixable,
            format!(
                "Failed to create worktree parent directory '{}': {err}",
                wt_parent.display()
            ),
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
            &[
                "worktree",
                "add",
                "-b",
                &branch,
                "--",
                &wt_path_str,
                &start_point,
            ],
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
async fn find_worktree_path_for_branch(
    root_dir: &Path,
    branch: &str,
) -> AppResult<Option<PathBuf>> {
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
        &[
            "status",
            "--porcelain=v1",
            "-uall",
            "--",
            ".",
            ":(exclude).worktrees",
        ],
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
                code = "GIT-025",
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
        let cp_overwrite = parse_would_overwrite_files(&cp_err);
        if !cp_overwrite.is_empty() {
            return Ok(WorktreeMergeOutcome::Conflict {
                files: cp_overwrite,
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
            code = "GIT-025",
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

    let overwrite_conflicts = parse_would_overwrite_files(&m_err);
    if !overwrite_conflicts.is_empty() {
        return Ok(WorktreeMergeOutcome::Conflict {
            files: overwrite_conflicts,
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

fn parse_would_overwrite_files(stderr: &str) -> Vec<String> {
    let mut collecting = false;
    let mut files = Vec::new();
    for line in stderr.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("would be overwritten by merge")
            || lower.contains("would be overwritten by cherry-pick")
            || lower.contains("untracked working tree files would be overwritten")
        {
            collecting = true;
            continue;
        }
        if collecting {
            if line.starts_with('\t') || line.starts_with("        ") {
                let path = line.trim();
                if !path.is_empty() {
                    files.push(path.to_string());
                }
            } else if !line.trim().is_empty() {
                collecting = false;
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Computes `git diff base_ref..head_ref` (committing any uncommitted edits inside an active
/// branch worktree first so newly created untracked files are captured accurately) along with
/// the sorted list of changed file paths (R15).
pub async fn git_diff_range(
    cwd: &str,
    base_ref: &str,
    head_ref: Option<&str>,
) -> AppResult<(String, Vec<String>)> {
    let dir = require_existing_dir(cwd, "Git diff range cwd")?;
    let base = validate_snapshot_ref(base_ref)?;
    let (head_spec, head_branch_opt) = match head_ref.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let validated = validate_snapshot_ref(raw)?;
            (validated.clone(), Some(validated))
        }
        None => ("HEAD".to_string(), None),
    };

    if let Some(ref branch) = head_branch_opt {
        if dir.is_dir() {
            commit_dirty_worktree_changes(&dir, branch).await?;
        }
    }

    let range = format!("{base}..{head_spec}");
    let (diff_code, mut diff_out, diff_err) =
        run_git(&dir, &["diff", &range, "--", ".", ":(exclude).worktrees"]).await?;
    if diff_code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff {range} failed: {}", diff_err.trim()),
        ));
    }

    let (names_code, names_out, names_err) = run_git(
        &dir,
        &[
            "diff",
            "--name-only",
            &range,
            "--",
            ".",
            ":(exclude).worktrees",
        ],
    )
    .await?;
    if names_code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff --name-only {range} failed: {}", names_err.trim()),
        ));
    }

    let mut changed_files: Vec<String> = names_out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToString::to_string)
        .collect();
    changed_files.sort();
    changed_files.dedup();

    const MAX_RANGE_DIFF_BYTES: usize = 512 * 1024;
    if diff_out.len() > MAX_RANGE_DIFF_BYTES {
        let mut cut = MAX_RANGE_DIFF_BYTES;
        while cut > 0 && !diff_out.is_char_boundary(cut) {
            cut -= 1;
        }
        diff_out.truncate(cut);
        diff_out.push_str("\n...[diff truncated at 512 KiB]");
    }
    Ok((diff_out, changed_files))
}

/// Lists all active Git worktrees and local branches under `root_path` whose branch name starts
/// with `branch_prefix` (e.g. `noexp/fanout/<sid>/`), used to assert zero leftover fanout
/// worktrees and branches after merge or discard (R15).
pub async fn list_worktrees_and_branches(
    root_path: &str,
    branch_prefix: &str,
) -> AppResult<(Vec<String>, Vec<String>)> {
    let root_dir = require_existing_dir(root_path, "Workspace root")?;
    let prefix = branch_prefix.trim();
    if prefix.is_empty() || prefix.starts_with('-') || prefix.contains("..") {
        return Err(AppError::InvalidInput(format!(
            "Invalid branch prefix: '{prefix}'"
        )));
    }

    let sanitized_dir_prefix = {
        let stripped = match prefix.strip_prefix("noexp/") {
            Some(rest) if !rest.is_empty() => rest,
            Some(_) | None => prefix,
        };
        sanitize_worktree_dir_name(stripped)
    };

    let (wt_code, wt_out, wt_err) =
        run_git(&root_dir, &["worktree", "list", "--porcelain"]).await?;
    if wt_code != 0 {
        return Err(AppError::coded(
            "GIT-017",
            ErrorClass::Transient,
            format!("git worktree list failed: {}", wt_err.trim()),
        ));
    }

    let mut matching_worktrees = Vec::new();
    let mut current_path: Option<String> = None;
    let mut current_branch: Option<String> = None;
    let ref_prefix = format!("refs/heads/{prefix}");

    let flush_entry =
        |path_opt: &mut Option<String>, branch_opt: &mut Option<String>, out: &mut Vec<String>| {
            if let Some(p) = path_opt.take() {
                let branch_matches = match branch_opt.take() {
                    Some(b) => b.starts_with(&ref_prefix),
                    None => false,
                };
                let leaf_matches = Path::new(&p)
                    .file_name()
                    .and_then(OsStr::to_str)
                    .is_some_and(|leaf| leaf.starts_with(&sanitized_dir_prefix));
                if branch_matches || leaf_matches {
                    out.push(p);
                }
            } else {
                let _unused = branch_opt.take();
            }
        };

    for line in wt_out.lines() {
        let trimmed = line.trim();
        if let Some(p) = trimmed.strip_prefix("worktree ") {
            flush_entry(
                &mut current_path,
                &mut current_branch,
                &mut matching_worktrees,
            );
            current_path = Some(strip_verbatim_prefix(p.trim()));
        } else if let Some(b) = trimmed.strip_prefix("branch ") {
            current_branch = Some(b.trim().to_string());
        } else if trimmed.is_empty() {
            flush_entry(
                &mut current_path,
                &mut current_branch,
                &mut matching_worktrees,
            );
        }
    }
    flush_entry(
        &mut current_path,
        &mut current_branch,
        &mut matching_worktrees,
    );

    let pattern = format!("{prefix}*");
    let (br_code, br_out, br_err) = run_git(
        &root_dir,
        &[
            "branch",
            "--list",
            "--format=%(refname:short)",
            "--",
            &pattern,
        ],
    )
    .await?;
    if br_code != 0 {
        return Err(AppError::coded(
            "GIT-017",
            ErrorClass::Transient,
            format!("git branch --list failed: {}", br_err.trim()),
        ));
    }
    let mut matching_branches: Vec<String> = br_out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.starts_with(prefix))
        .map(ToString::to_string)
        .collect();
    matching_worktrees.sort();
    matching_worktrees.dedup();
    matching_branches.sort();
    matching_branches.dedup();
    Ok((matching_worktrees, matching_branches))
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
        let (rm_code, _, rm_err) = run_git(
            &root_dir,
            &["worktree", "remove", "--force", "--", &clean_wt],
        )
        .await?;
        if rm_code != 0 {
            let wt_p = Path::new(&clean_wt);
            if wt_p.exists() {
                if let Err(fs_err) = fs::remove_dir_all(wt_p) {
                    return Err(AppError::coded(
                        "GIT-026",
                        ErrorClass::Transient,
                        format!(
                            "Failed removing worktree '{}': git={}, fs={fs_err}",
                            clean_wt,
                            rm_err.trim()
                        ),
                    ));
                }
            }
            let (prune_code, _, prune_err) = run_git(&root_dir, &["worktree", "prune"]).await?;
            if prune_code != 0 {
                return Err(AppError::coded(
                    "GIT-026",
                    ErrorClass::Transient,
                    format!(
                        "Removed the directory of worktree '{}' but git worktree prune failed: {}",
                        clean_wt,
                        prune_err.trim()
                    ),
                ));
            }
            // INFRA-07-WT: prune skips locked worktrees, so the registration can survive. Ask Git
            // itself: the directory may have been gone before this call (INFRA-07b).
            if registered_worktree(&root_dir, wt_p).await? {
                return Err(AppError::coded(
                    "GIT-026",
                    ErrorClass::Transient,
                    format!(
                        "Worktree '{}' is still registered in Git after removal: {}",
                        clean_wt,
                        rm_err.trim()
                    ),
                ));
            }
        }
    }

    if let Some(raw_branch) = branch_name.map(str::trim).filter(|s| !s.is_empty()) {
        let branch = validate_git_branch_name(raw_branch)?;
        let full_ref = format!("refs/heads/{branch}");
        let (exists_code, _, _) =
            run_git(&root_dir, &["show-ref", "--verify", "--quiet", &full_ref]).await?;
        if exists_code == 0 {
            let (del_code, _, del_err) =
                run_git(&root_dir, &["branch", "-D", "--", &branch]).await?;
            if del_code != 0 {
                return Err(AppError::coded(
                    "GIT-027",
                    ErrorClass::Transient,
                    format!(
                        "Failed deleting worktree branch '{branch}': {}",
                        del_err.trim()
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Whether `git worktree list --porcelain` in `root_dir` still lists `wt_dir`. A failed listing
/// is an error: removal cannot be confirmed.
async fn registered_worktree(root_dir: &Path, wt_dir: &Path) -> AppResult<bool> {
    let (code, stdout, stderr) = run_git(root_dir, &["worktree", "list", "--porcelain"]).await?;
    if code != 0 {
        return Err(AppError::coded(
            "GIT-026",
            ErrorClass::Transient,
            format!(
                "Could not confirm that worktree '{}' was removed: git worktree list failed: {}",
                wt_dir.display(),
                stderr.trim()
            ),
        ));
    }
    Ok(porcelain_lists(&stdout, wt_dir))
}

/// Whether `git worktree list --porcelain` output lists `wt_dir`.
fn porcelain_lists(porcelain: &str, wt_dir: &Path) -> bool {
    let wanted = comparable_path(wt_dir);
    porcelain
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .any(|listed| comparable_path(Path::new(&strip_verbatim_prefix(listed.trim()))) == wanted)
}

/// `path` with symlinks resolved as far as it exists (`/var` is `/private/var` on macOS), so a
/// directory that is already gone still compares equal to Git's listing of it.
fn comparable_path(path: &Path) -> PathBuf {
    if let Ok(resolved) = path.canonicalize() {
        return resolved;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => comparable_path(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// The worktree's administrative directory (`<repo>/.git/worktrees/<name>`), read from the
/// `gitdir:` line of its `.git` file. Git keeps the worktree registered while it exists.
fn worktree_admin_dir(wt_dir: &Path) -> Option<PathBuf> {
    let content = fs::read_to_string(wt_dir.join(".git")).ok()?;
    let gitdir_raw = content
        .lines()
        .find_map(|line| line.trim().strip_prefix("gitdir:"))
        .map(str::trim)?;
    Some(PathBuf::from(strip_verbatim_prefix(gitdir_raw)))
}

fn parse_parent_repo_and_branch_from_worktree(wt_dir: &Path) -> (Option<PathBuf>, Option<String>) {
    let Some(gitdir) = worktree_admin_dir(wt_dir) else {
        return (None, None);
    };
    let real_branch = match fs::read_to_string(gitdir.join("HEAD")) {
        Ok(head) => head
            .trim()
            .strip_prefix("ref: refs/heads/")
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .map(ToString::to_string),
        Err(_) => None,
    };
    // Expected layout: `<repo>/.git/worktrees/<name>`
    let Some(worktrees_parent) = gitdir.parent() else {
        return (None, real_branch);
    };
    if worktrees_parent.file_name().and_then(OsStr::to_str) != Some("worktrees") {
        return (None, real_branch);
    }
    let parent_repo = worktrees_parent
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    (parent_repo, real_branch)
}

/// One startup cleanup step that failed for an orphaned worktree (INFRA-07-WT).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanCleanupFailure {
    pub path: PathBuf,
    pub step: WorktreeCleanupStep,
    pub detail: String,
    /// The repository the leftover worktree belongs to, when its `.git` file names one.
    pub repository: Option<PathBuf>,
    /// The branch the cleanup tried to delete with it, when it belongs to a repository.
    pub branch: Option<String>,
    /// Whether the next start finds this leftover again. The cleanup keeps the directory while Git
    /// still lists the worktree; once Git removed the directory but left the branch, nothing under
    /// `<data_dir>/worktrees` points to it any more (INFRA-07c).
    pub checked_again_at_next_start: bool,
}

/// Result of [`cleanup_orphaned_worktrees_sync`]. An orphan with any failed step is not counted
/// in `cleaned`; every failed step is listed in `failures` for the caller to report.
#[derive(Debug, Default)]
pub struct OrphanWorktreeCleanup {
    pub cleaned: usize,
    pub failures: Vec<OrphanCleanupFailure>,
}

fn cleanup_git(git_bin: &str, repo: &Path) -> ProcessSpec {
    ProcessSpec::new(git_bin)
        .current_dir(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
}

/// Runs one git cleanup step synchronously; `Ok` carries stdout, `Err` the exit status and stderr.
fn run_git_cleanup_step(git_bin: &str, repo: &Path, args: &[&str]) -> Result<String, String> {
    match process::run_blocking(cleanup_git(git_bin, repo).args(args), None) {
        Ok(out) if out.status.success() => {
            Ok(String::from_utf8_lossy(&out.stdout.bytes).into_owned())
        }
        Ok(out) => Err(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr.bytes).trim()
        )),
        Err(err) => Err(format!("git {} could not run: {err}", args.join(" "))),
    }
}

/// Synchronous startup orphan worktree cleaner used at `AppContext` boot (R2 + R5).
/// Removes any lingering `<data_dir>/worktrees/*` left behind by crashed sub-runs or fanouts.
/// A leftover Git still lists (for example a locked worktree) keeps its directory and is reported
/// again at every start until the user removes it.
pub fn cleanup_orphaned_worktrees_sync(data_dir: &Path) -> OrphanWorktreeCleanup {
    let mut outcome = OrphanWorktreeCleanup::default();
    let worktrees_dir = data_dir.join("worktrees");
    if !worktrees_dir.is_dir() {
        return outcome;
    }
    let entries = match fs::read_dir(&worktrees_dir) {
        Ok(rd) => rd,
        Err(err) => {
            outcome.failures.push(OrphanCleanupFailure {
                path: worktrees_dir,
                step: WorktreeCleanupStep::Scan,
                detail: err.to_string(),
                repository: None,
                branch: None,
                checked_again_at_next_start: true,
            });
            return outcome;
        }
    };

    let git_bin = resolve_git_binary();
    for entry_res in entries {
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                outcome.failures.push(OrphanCleanupFailure {
                    path: worktrees_dir.clone(),
                    step: WorktreeCleanupStep::Scan,
                    detail: err.to_string(),
                    repository: None,
                    branch: None,
                    checked_again_at_next_start: true,
                });
                continue;
            }
        };
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        let (parent_repo, real_branch) = parse_parent_repo_and_branch_from_worktree(&path);
        let candidate_branch = match real_branch {
            Some(b) => b,
            None => format!("noexp/{dir_name}"),
        };
        let repository = parent_repo.clone().filter(|repo| repo.is_dir());
        let branch = repository
            .as_ref()
            .filter(|_| validate_git_branch_name(&candidate_branch).is_ok())
            .map(|_| candidate_branch.clone());
        let mut failures = Vec::new();
        let mut fail = |step: WorktreeCleanupStep, detail: String| {
            failures.push(OrphanCleanupFailure {
                path: path.clone(),
                step,
                detail,
                repository: repository.clone(),
                branch: branch.clone(),
                checked_again_at_next_start: false,
            });
        };
        let wt_str = strip_verbatim_prefix(&path.to_string_lossy());

        // INFRA-07c: while Git still lists the worktree its directory stays, so the next start
        // finds the leftover again and reports it until it is really gone.
        let mut still_registered = false;
        if let Some(repo) = parent_repo.as_deref().filter(|repo| repo.is_dir()) {
            let remove = ["worktree", "remove", "--force", "--", wt_str.as_str()];
            let removed = run_git_cleanup_step(&git_bin, repo, &remove);
            let pruned = run_git_cleanup_step(&git_bin, repo, &["worktree", "prune"]);
            if let Err(detail) = removed {
                let list = ["worktree", "list", "--porcelain"];
                match run_git_cleanup_step(&git_bin, repo, &list) {
                    // Git refused a directory it does not list: nothing is registered, the
                    // directory is deleted below.
                    Ok(listing) if !porcelain_lists(&listing, &path) => tracing::info!(
                        module = "GIT",
                        code = "WKS-040",
                        worktree = %path.display(),
                        error = %detail,
                        "Leftover directory is not a registered worktree; deleting it"
                    ),
                    Ok(_) => {
                        still_registered = true;
                        fail(WorktreeCleanupStep::WorktreeRemove, detail);
                    }
                    Err(list_err) => {
                        still_registered = true;
                        fail(
                            WorktreeCleanupStep::WorktreeRemove,
                            format!("{detail}; registration unknown: {list_err}"),
                        );
                    }
                }
            }
            if let Err(detail) = pruned {
                fail(WorktreeCleanupStep::WorktreePrune, detail);
            }
            if validate_git_branch_name(&candidate_branch).is_ok() {
                let full_ref = format!("refs/heads/{candidate_branch}");
                // `show-ref --verify --quiet` exits 1 when the branch does not exist.
                let lookup = process::run_blocking(
                    cleanup_git(&git_bin, repo)
                        .args(["show-ref", "--verify", "--quiet", &full_ref]),
                    None,
                )
                .map(|out| out.status);
                match lookup.map(|status| status.code()) {
                    Ok(Some(0)) => {
                        let delete = ["branch", "-D", "--", candidate_branch.as_str()];
                        if let Err(detail) = run_git_cleanup_step(&git_bin, repo, &delete) {
                            fail(WorktreeCleanupStep::BranchDelete, detail);
                        }
                    }
                    Ok(Some(1)) => {}
                    Ok(code) => fail(
                        WorktreeCleanupStep::BranchLookup,
                        format!("git show-ref {full_ref} exited with {code:?}"),
                    ),
                    Err(err) => fail(
                        WorktreeCleanupStep::BranchLookup,
                        format!("git show-ref could not run: {err}"),
                    ),
                }
            }
        }

        if !still_registered && path.exists() {
            if let Err(err) = fs::remove_dir_all(&path) {
                fail(WorktreeCleanupStep::DirectoryRemove, err.to_string());
            }
        }
        if !failures.is_empty() {
            let checked_again = path.exists();
            for failure in &mut failures {
                failure.checked_again_at_next_start = checked_again;
            }
            outcome.failures.append(&mut failures);
            continue;
        }
        tracing::info!(
            module = "GIT",
            code = "WKS-040",
            worktree = %path.display(),
            branch = %candidate_branch,
            "Cleaned orphaned sub-run worktree on startup (R2/R5)"
        );
        outcome.cleaned += 1;
    }
    outcome
}
