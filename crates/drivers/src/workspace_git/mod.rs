//! T3 Git Worktree, Diff, and Non-Destructive Turn Checkpoint driver
//! (`crates/drivers/src/workspace_git/mod.rs`).
//!
//! All `git` invocations use pure argument arrays (zero shell interpolation), explicit `--`
//! option terminators, strict branch-name validation, `GIT_TERMINAL_PROMPT=0`, and Windows
//! `\\?\` verbatim path prefix stripping.

pub mod host;

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use chrono::Utc;
use tokio::process::Command;
use uuid::Uuid;

use kernel::{AppError, AppResult, ErrorClass, GitCheckpoint, WorkspaceStatus};

use crate::terminal::strip_verbatim_prefix;

pub use host::LocalWorkspaceHost;

const GIT_CMD_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_DIFF_BYTES: usize = 512 * 1024;
const MAX_CHANGED_FILES_REPORTED: usize = 200;
const CHECKPOINT_REF_PREFIX: &str = "refs/noexp-checkpoints/";

/// Validates a Git branch name with strict allowlist & option-injection guards.
pub fn validate_git_branch_name(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(AppError::InvalidInput(
            "Git branch name must be 1..=120 characters".to_string(),
        ));
    }
    if name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.starts_with('.')
        || name.ends_with('.')
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.contains("/.")
    {
        return Err(AppError::InvalidInput(format!(
            "Invalid or unsafe Git branch name: '{name}'"
        )));
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/' | b'.'))
    {
        return Err(AppError::InvalidInput(format!(
            "Git branch name contains disallowed characters: '{name}'"
        )));
    }
    Ok(name.to_string())
}

/// Validates a snapshot commit SHA or `refs/noexp-checkpoints/*` ref before passing to `git`.
pub fn validate_snapshot_ref(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 160 || trimmed.starts_with('-') {
        return Err(AppError::InvalidInput(format!(
            "Invalid checkpoint snapshot ref: '{trimmed}'"
        )));
    }
    if trimmed.contains("..") || trimmed.contains("//") || trimmed.contains("@{") {
        return Err(AppError::InvalidInput(format!(
            "Unsafe checkpoint snapshot ref: '{trimmed}'"
        )));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/' | b'.'))
    {
        return Err(AppError::InvalidInput(format!(
            "Disallowed characters in snapshot ref: '{trimmed}'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Converts a validated branch name into a flat directory name safe inside `.worktrees/`.
pub fn sanitize_worktree_dir_name(branch: &str) -> String {
    branch
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// Resolves the `git` binary path across macOS, Linux, and Windows.
pub fn resolve_git_binary() -> String {
    let path_var = std::env::var_os("PATH");
    resolve_git_binary_with_env(cfg!(windows), path_var.as_deref())
}

pub fn resolve_git_binary_with_env(is_windows: bool, path_var: Option<&OsStr>) -> String {
    let name = if is_windows { "git.exe" } else { "git" };
    if let Some(raw_path) = path_var {
        for dir in std::env::split_paths(raw_path) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let candidate = dir.join(name);
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    let fallbacks: &[&str] = if is_windows {
        &[
            r"C:\Program Files\Git\cmd\git.exe",
            r"C:\Program Files\Git\bin\git.exe",
        ]
    } else {
        &["/usr/bin/git", "/opt/homebrew/bin/git", "/usr/local/bin/git"]
    };
    for fb in fallbacks {
        if Path::new(fb).is_file() {
            return (*fb).to_string();
        }
    }
    name.to_string()
}

async fn run_git_with_env(
    cwd: &Path,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
) -> AppResult<(i32, String, String)> {
    let git_bin = resolve_git_binary();
    let mut cmd = Command::new(&git_bin);
    cmd.args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }

    let child = cmd.spawn().map_err(|err| {
        AppError::coded(
            "GIT-001",
            ErrorClass::UserFixable,
            format!("Failed to launch git binary '{git_bin}': {err}"),
        )
    })?;

    let output = tokio::time::timeout(GIT_CMD_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| {
            AppError::coded(
                "GIT-002",
                ErrorClass::Transient,
                format!("git {:?} timed out after {}s", args, GIT_CMD_TIMEOUT.as_secs()),
            )
        })?
        .map_err(|err| {
            AppError::coded(
                "GIT-003",
                ErrorClass::Transient,
                format!("git {:?} wait failed: {err}", args),
            )
        })?;

    Ok((
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

async fn run_git(cwd: &Path, args: &[&str]) -> AppResult<(i32, String, String)> {
    run_git_with_env(cwd, args, &[]).await
}

fn require_existing_dir(raw: &str, label: &str) -> AppResult<PathBuf> {
    let clean = strip_verbatim_prefix(raw);
    if clean.is_empty() {
        return Err(AppError::InvalidInput(format!("{label} cannot be empty")));
    }
    let path = PathBuf::from(&clean);
    if !path.exists() || !path.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "{label} does not exist or is not a directory: {clean}"
        )));
    }
    Ok(path)
}

fn detect_context_files(active_dir: &Path, root_dir: &Path) -> Vec<String> {
    let candidates = ["CLAUDE.md", "AGENTS.md", ".claude/CLAUDE.md", "README.md"];
    let mut found = Vec::new();
    for rel in candidates {
        if active_dir.join(rel).is_file() || root_dir.join(rel).is_file() {
            found.push(rel.to_string());
        }
    }
    found
}

fn is_internal_worktree_path(path: &str) -> bool {
    let trimmed = path.trim().trim_start_matches("./");
    trimmed == ".worktrees"
        || trimmed.starts_with(".worktrees/")
        || trimmed.starts_with(".worktrees\\")
}

fn parse_porcelain_paths(stdout: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in stdout.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw_path = line[3..].trim();
        // Handle rename syntax `old -> new`
        let effective = raw_path
            .rsplit_once(" -> ")
            .map(|(_, new_p)| new_p.trim())
            .unwrap_or(raw_path);
        let unquoted = effective.trim_matches('"');
        if !unquoted.is_empty() && !is_internal_worktree_path(unquoted) {
            paths.push(unquoted.to_string());
        }
    }
    paths
}

/// Inspects a local project directory (or active Git worktree): detects Git repo status,
/// active branch, dirty count, changed files, and root `CLAUDE.md` / `AGENTS.md` context files.
pub async fn inspect_workspace(
    root_path: &str,
    worktree_path: Option<&str>,
) -> AppResult<WorkspaceStatus> {
    let root_dir = require_existing_dir(root_path, "Workspace root")?;
    let clean_root = strip_verbatim_prefix(&root_dir.to_string_lossy());
    let clean_wt = worktree_path
        .map(strip_verbatim_prefix)
        .filter(|s| !s.is_empty());
    let active_dir = match clean_wt.as_deref() {
        Some(wt) => require_existing_dir(wt, "Worktree path")?,
        None => root_dir.clone(),
    };

    let context_files = detect_context_files(&active_dir, &root_dir);
    // M13 #3: Run all three read-only git inspection subprocesses concurrently via tokio::join!
    // so workspace inspection latency is bounded by max(git) instead of sum(git).
    let (inside_res, sym_res, status_res) = tokio::join!(
        run_git(&active_dir, &["rev-parse", "--is-inside-work-tree"]),
        run_git(&active_dir, &["symbolic-ref", "--short", "HEAD"]),
        run_git(
            &active_dir,
            &[
                "status",
                "--porcelain=v1",
                "-uall",
                "--",
                ".",
                ":(exclude).worktrees",
            ],
        )
    );
    let (code, inside_out, _) = inside_res?;
    let is_git_repo = code == 0 && inside_out.trim() == "true";

    if !is_git_repo {
        return Ok(WorkspaceStatus {
            root_path: clean_root,
            worktree_path: clean_wt,
            branch: None,
            is_git_repo: false,
            dirty_count: 0,
            changed_files: Vec::new(),
            context_files,
            checkpoints: Vec::new(),
        });
    }

    let (sym_code, sym_out, _) = sym_res?;
    let branch = if sym_code == 0 && !sym_out.trim().is_empty() {
        Some(sym_out.trim().to_string())
    } else {
        let (det_code, det_out, _) = run_git(&active_dir, &["rev-parse", "--short", "HEAD"]).await?;
        if det_code == 0 && !det_out.trim().is_empty() {
            Some(format!("detached@{}", det_out.trim()))
        } else {
            None
        }
    };
    let (st_code, st_out, st_err) = status_res?;
    if st_code != 0 {
        return Err(AppError::coded(
            "GIT-004",
            ErrorClass::Transient,
            format!("git status failed: {}", st_err.trim()),
        ));
    }

    let all_changed = parse_porcelain_paths(&st_out);
    let dirty_count = all_changed.len() as u32;
    let changed_files = all_changed
        .into_iter()
        .take(MAX_CHANGED_FILES_REPORTED)
        .collect();

    Ok(WorkspaceStatus {
        root_path: clean_root,
        worktree_path: clean_wt,
        branch,
        is_git_repo: true,
        dirty_count,
        changed_files,
        context_files,
        checkpoints: Vec::new(),
    })
}

/// Creates an isolated Git worktree under `<root>/.worktrees/<sanitized_branch>`.
/// Returns `(worktree_path, validated_branch_name)`.
pub async fn create_worktree(root_path: &str, branch_name: &str) -> AppResult<(String, String)> {
    let root_dir = require_existing_dir(root_path, "Workspace root")?;
    let branch = validate_git_branch_name(branch_name)?;

    let (head_code, _, head_err) = run_git(&root_dir, &["rev-parse", "--verify", "HEAD"]).await?;
    if head_code != 0 {
        return Err(AppError::InvalidInput(format!(
            "Workspace must be an initialized Git repository with at least one commit: {}",
            head_err.trim()
        )));
    }

    let wt_parent = root_dir.join(".worktrees");
    fs::create_dir_all(&wt_parent).map_err(|err| {
        AppError::coded(
            "GIT-005",
            ErrorClass::UserFixable,
            format!("Failed to create .worktrees directory: {err}"),
        )
    })?;

    let safe_dir = sanitize_worktree_dir_name(&branch);
    let wt_path = wt_parent.join(&safe_dir);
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
            &["worktree", "add", "-b", &branch, "--", &wt_path_str, "HEAD"],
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

    let resolved_path = wt_path
        .canonicalize()
        .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
        .unwrap_or(wt_path_str);

    Ok((resolved_path, branch))
}

/// Returns unified diff against `HEAD` (including untracked file summary), capped at 512 KiB.
pub async fn git_diff(cwd: &str) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Git diff cwd")?;
    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Err(AppError::InvalidInput(format!(
            "Directory is not a Git repository: {}",
            dir.display()
        )));
    }

    let (has_head, _, _) = run_git(&dir, &["rev-parse", "--verify", "HEAD"]).await?;
    let mut combined = if has_head == 0 {
        let (code, out, err) =
            run_git(&dir, &["diff", "HEAD", "--", ".", ":(exclude).worktrees"]).await?;
        if code != 0 {
            return Err(AppError::coded(
                "GIT-007",
                ErrorClass::Transient,
                format!("git diff failed: {}", err.trim()),
            ));
        }
        out
    } else {
        let (_, unstaged, _) = run_git(&dir, &["diff", "--", ".", ":(exclude).worktrees"]).await?;
        let (_, staged, _) =
            run_git(&dir, &["diff", "--cached", "--", ".", ":(exclude).worktrees"]).await?;
        format!("{staged}{unstaged}")
    };

    let (u_code, u_out, _) = run_git(
        &dir,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "--",
            ".",
            ":(exclude).worktrees",
        ],
    )
    .await?;
    if u_code == 0 {
        let untracked: Vec<&str> = u_out
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !is_internal_worktree_path(l))
            .collect();
        if !untracked.is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str("# Untracked files:\n");
            for path in untracked.iter().take(100) {
                combined.push_str(&format!("?? {path}\n"));
            }
        }
    }

    if combined.len() > MAX_DIFF_BYTES {
        let mut cut = MAX_DIFF_BYTES;
        while cut > 0 && !combined.is_char_boundary(cut) {
            cut -= 1;
        }
        combined.truncate(cut);
        combined.push_str("\n...[diff truncated at 512 KiB]");
    }
    Ok(combined)
}

/// Captures a 100% non-destructive Git checkpoint commit (tracked + staged + untracked files)
/// using a temporary `GIT_INDEX_FILE` so the user's working tree, real index, and `git stash`
/// stack remain completely untouched. Anchors the snapshot under `refs/noexp-checkpoints/<id>`.
pub async fn create_checkpoint(
    conversation_id: &str,
    cwd: &str,
    label: &str,
) -> AppResult<GitCheckpoint> {
    let dir = require_existing_dir(cwd, "Checkpoint cwd")?;
    let (head_code, head_out, head_err) = run_git(&dir, &["rev-parse", "--verify", "HEAD"]).await?;
    if head_code != 0 {
        return Err(AppError::InvalidInput(format!(
            "Cannot create checkpoint without an initial Git commit: {}",
            head_err.trim()
        )));
    }
    let head_sha = head_out.trim().to_string();

    let (_, st_out, _) = run_git(
        &dir,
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
    let files_changed = parse_porcelain_paths(&st_out).len() as u32;

    let cp_id = Uuid::new_v4().to_string();
    let clean_label = if label.trim().is_empty() {
        "Turn checkpoint".to_string()
    } else {
        label.trim().to_string()
    };

    let snapshot_sha = if files_changed == 0 {
        head_sha
    } else {
        capture_worktree_snapshot_commit(&dir, &head_sha, &cp_id, &clean_label).await?
    };

    let anchor_ref = format!("{CHECKPOINT_REF_PREFIX}{cp_id}");
    let (ref_code, _, ref_err) =
        run_git(&dir, &["update-ref", &anchor_ref, &snapshot_sha]).await?;
    if ref_code != 0 {
        return Err(AppError::coded(
            "GIT-009",
            ErrorClass::Transient,
            format!("Failed to anchor checkpoint ref: {}", ref_err.trim()),
        ));
    }

    Ok(GitCheckpoint {
        id: cp_id,
        conversation_id: conversation_id.to_string(),
        label: clean_label,
        snapshot_ref: snapshot_sha,
        files_changed,
        created_at: Utc::now().to_rfc3339(),
    })
}

async fn capture_worktree_snapshot_commit(
    dir: &Path,
    head_sha: &str,
    cp_id: &str,
    label: &str,
) -> AppResult<String> {
    let (_, git_dir_out, _) = run_git(dir, &["rev-parse", "--git-dir"]).await?;
    let git_dir_raw = git_dir_out.trim();
    let git_dir = if Path::new(git_dir_raw).is_absolute() {
        PathBuf::from(git_dir_raw)
    } else {
        dir.join(git_dir_raw)
    };

    let tmp_index = std::env::temp_dir().join(format!("noexp-git-index-{cp_id}"));
    let real_index = git_dir.join("index");
    if real_index.is_file() {
        fs::copy(&real_index, &tmp_index).map_err(|err| {
            AppError::coded(
                "GIT-008",
                ErrorClass::Transient,
                format!("Failed to clone git index for non-destructive checkpoint: {err}"),
            )
        })?;
    }

    struct TempFileGuard(PathBuf);
    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            if self.0.exists() {
                if let Err(err) = fs::remove_file(&self.0) {
                    tracing::debug!(module = "GIT", error = %err, "Failed to clean temp git index");
                }
            }
        }
    }
    let _tmp_guard = TempFileGuard(tmp_index.clone());
    let env_pair = [("GIT_INDEX_FILE", tmp_index.as_os_str())];

    let (add_code, _, add_err) = run_git_with_env(
        dir,
        &["add", "-A", "--", ".", ":(exclude).worktrees"],
        &env_pair,
    )
    .await?;
    if add_code != 0 {
        return Err(AppError::coded(
            "GIT-008",
            ErrorClass::Transient,
            format!("git add -A on temp index failed: {}", add_err.trim()),
        ));
    }

    let (tree_code, tree_out, tree_err) = run_git_with_env(dir, &["write-tree"], &env_pair).await?;
    if tree_code != 0 {
        return Err(AppError::coded(
            "GIT-008",
            ErrorClass::Transient,
            format!("git write-tree failed: {}", tree_err.trim()),
        ));
    }
    let tree_sha = tree_out.trim();
    let commit_msg = format!("noexp checkpoint: {label}");
    let author_env = [
        ("GIT_AUTHOR_NAME", OsStr::new("noexp")),
        ("GIT_AUTHOR_EMAIL", OsStr::new("checkpoint@noexp.local")),
        ("GIT_COMMITTER_NAME", OsStr::new("noexp")),
        ("GIT_COMMITTER_EMAIL", OsStr::new("checkpoint@noexp.local")),
    ];
    let (commit_code, commit_out, commit_err) = run_git_with_env(
        dir,
        &["commit-tree", tree_sha, "-p", head_sha, "-m", &commit_msg],
        &author_env,
    )
    .await?;
    if commit_code != 0 {
        return Err(AppError::coded(
            "GIT-008",
            ErrorClass::Transient,
            format!("git commit-tree failed: {}", commit_err.trim()),
        ));
    }
    Ok(commit_out.trim().to_string())
}

fn is_safe_repo_relative_path(rel: &str) -> bool {
    if rel.is_empty()
        || rel == ".git"
        || rel.starts_with(".git/")
        || rel == ".worktrees"
        || rel.starts_with(".worktrees/")
    {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    !path.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

/// Safely rolls back the working tree in `cwd` to match `snapshot_ref` (restoring snapshot
/// files and removing untracked, staged, or post-checkpoint committed files not in the
/// snapshot, while keeping `.git` / `.worktrees` untouched and never following symlinks).
pub async fn rollback_checkpoint(cwd: &str, snapshot_ref: &str) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Rollback cwd")?;
    let clean_ref = validate_snapshot_ref(snapshot_ref)?;

    let verify_spec = format!("{clean_ref}^{{commit}}");
    let (v_code, resolved_out, v_err) =
        run_git(&dir, &["rev-parse", "--verify", &verify_spec]).await?;
    if v_code != 0 {
        return Err(AppError::NotFound(format!(
            "Checkpoint snapshot ref not found: {clean_ref} ({})",
            v_err.trim()
        )));
    }
    let commit_sha = resolved_out.trim().to_string();

    // Collect the exact set of files present in the checkpoint tree using NUL-delimited `-z`
    // so paths containing spaces, quotes, or non-ASCII characters are handled losslessly.
    let (ls_code, ls_out, ls_err) =
        run_git(&dir, &["ls-tree", "-r", "-z", "--name-only", &commit_sha]).await?;
    if ls_code != 0 {
        return Err(AppError::coded(
            "GIT-010",
            ErrorClass::Transient,
            format!("git ls-tree failed: {}", ls_err.trim()),
        ));
    }
    let snapshot_files: HashSet<String> = ls_out
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .collect();

    // Collect ALL current tracked (including post-checkpoint commits) and untracked files
    // via NUL-delimited `-z` so nothing created after the checkpoint can linger.
    let (cur_code, cur_out, cur_err) = run_git(
        &dir,
        &["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
    )
    .await?;
    if cur_code != 0 {
        return Err(AppError::coded(
            "GIT-010",
            ErrorClass::Transient,
            format!("git ls-files failed: {}", cur_err.trim()),
        ));
    }
    let current_files: Vec<String> = cur_out
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .collect();

    // Restore all files from snapshot into the working tree.
    if !snapshot_files.is_empty() {
        let (co_code, _, co_err) = run_git(&dir, &["checkout", &commit_sha, "--", "."]).await?;
        if co_code != 0 {
            return Err(AppError::coded(
                "GIT-011",
                ErrorClass::Transient,
                format!("git checkout snapshot failed: {}", co_err.trim()),
            ));
        }
    }

    // Remove extra files created after the checkpoint (untracked, staged, or committed),
    // enforcing Rule 6 path traversal guards and symlink_metadata (never following symlinks).
    let mut removed_extra: u32 = 0;
    for rel in current_files {
        if snapshot_files.contains(&rel) || !is_safe_repo_relative_path(&rel) {
            continue;
        }
        let target = dir.join(&rel);
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if (meta.is_file() || meta.file_type().is_symlink()) && fs::remove_file(&target).is_ok() {
                removed_extra = removed_extra.saturating_add(1);
            }
        }
    }

    // Reset index cleanly to HEAD so restored differences appear naturally in the working tree.
    let (rs_code, _, rs_err) = run_git(&dir, &["reset", "--mixed", "HEAD"]).await?;
    if rs_code != 0 {
        return Err(AppError::coded(
            "GIT-012",
            ErrorClass::Transient,
            format!("git reset --mixed HEAD failed after rollback: {}", rs_err.trim()),
        ));
    }

    let short_sha: String = commit_sha.chars().take(10).collect();
    Ok(format!(
        "Rolled back workspace to checkpoint {short_sha} (restored {} snapshot file(s), removed {removed_extra} extra file(s))",
        snapshot_files.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_name_validator_accepts_valid_and_blocks_injection() {
        assert_eq!(
            validate_git_branch_name("feat/t3c-worktree_1.0").expect("valid branch"),
            "feat/t3c-worktree_1.0"
        );
        for bad in [
            "",
            "-evil-flag",
            "--orphan",
            "feat/../escape",
            "feat//double",
            "branch.lock",
            "branch with spaces",
            "branch;rm -rf /",
            "refs@{0}",
        ] {
            assert!(
                validate_git_branch_name(bad).is_err(),
                "expected branch '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn sanitize_worktree_dir_flattens_slashes() {
        assert_eq!(
            sanitize_worktree_dir_name("wt/t3c-p1-sec"),
            "wt-t3c-p1-sec"
        );
    }

    #[test]
    fn safe_repo_relative_path_blocks_traversal_and_reserved_dirs() {
        assert!(is_safe_repo_relative_path("src/main.rs"));
        assert!(is_safe_repo_relative_path("中文 目录/file with space.txt"));
        for bad in [
            "",
            "/etc/passwd",
            "../outside.txt",
            "src/../../escape.txt",
            ".git",
            ".git/HEAD",
            ".worktrees",
            ".worktrees/wt1/foo.rs",
        ] {
            assert!(
                !is_safe_repo_relative_path(bad),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[tokio::test]
    async fn inspect_diff_and_checkpoint_exclude_internal_worktrees_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = resolve_git_binary();
        for args in [
            vec!["init"],
            vec!["config", "user.name", "noexp-test"],
            vec!["config", "user.email", "test@noexp.local"],
        ] {
            let st = std::process::Command::new(&git)
                .args(&args)
                .current_dir(dir.path())
                .status()
                .expect("git init/config");
            assert!(st.success());
        }
        fs::write(dir.path().join("README.md"), "hello\n").expect("write readme");
        let add = std::process::Command::new(&git)
            .args(["add", "-A"])
            .current_dir(dir.path())
            .status()
            .expect("git add");
        assert!(add.success());
        let commit = std::process::Command::new(&git)
            .args(["commit", "-m", "init"])
            .current_dir(dir.path())
            .status()
            .expect("git commit");
        assert!(commit.success());

        // Create a real isolated worktree inside `.worktrees/` (NOT listed in .gitignore)
        let root_str = dir.path().to_string_lossy().into_owned();
        let (wt_path, _) = create_worktree(&root_str, "feat/wt-ignore-check")
            .await
            .expect("create_worktree");
        fs::write(Path::new(&wt_path).join("scratch.txt"), "inside worktree\n")
            .expect("write inside worktree");

        let status = inspect_workspace(&root_str, None)
            .await
            .expect("inspect root");
        assert_eq!(
            status.dirty_count, 0,
            ".worktrees/ must be excluded from dirty_count: {:?}",
            status.changed_files
        );
        let diff = git_diff(&root_str).await.expect("git_diff root");
        assert!(
            !diff.contains(".worktrees"),
            ".worktrees/ must be excluded from git_diff: {diff}"
        );
        let cp = create_checkpoint("conv-wt-excl", &root_str, "clean root")
            .await
            .expect("create_checkpoint root");
        assert_eq!(cp.files_changed, 0);
    }
}
