//! R3 Per-Turn Temp-Index Git Checkpoints, Safe Rollback, Single-File Revert,
//! Conversation Cleanup, and U13 Legacy Ref Migration (`crates/drivers/src/workspace_git/checkpoint.rs`).
//!
//! Invariant: EVERY checkpoint creation, rollback, and single-file revert captures `HEAD` SHA
//! and user `.git/index` SHA-256 before AND after the operation and fails with `GIT-019` if
//! either was mutated.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use uuid::Uuid;

use kernel::{sha256_hex, AppError, AppResult, ErrorClass, GitCheckpoint};

use crate::workspace_git::{
    is_safe_repo_relative_path, parse_porcelain_paths, require_existing_dir, run_git,
    run_git_with_env, validate_snapshot_ref,
};

pub const CHECKPOINT_REF_ROOT: &str = "refs/noexp/checkpoints/";
pub const LEGACY_CHECKPOINT_REF_PREFIX: &str = "refs/noexp-checkpoints/";

/// RAII temporary directory holding an isolated `GIT_INDEX_FILE`, always removed on drop.
pub(crate) struct TempIndexDir {
    dir: PathBuf,
    index_path: PathBuf,
}

impl TempIndexDir {
    pub(crate) fn create(prefix: &str) -> AppResult<Self> {
        let dir = std::env::temp_dir().join(format!("noexp-{prefix}-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).map_err(|err| {
            AppError::coded(
                "GIT-008",
                ErrorClass::Transient,
                format!("Failed to create temp directory for GIT_INDEX_FILE: {err}"),
            )
        })?;
        let index_path = dir.join("index");
        Ok(Self { dir, index_path })
    }

    pub(crate) fn index_os_str(&self) -> &OsStr {
        self.index_path.as_os_str()
    }
}

impl Drop for TempIndexDir {
    fn drop(&mut self) {
        if self.dir.exists() {
            if let Err(err) = fs::remove_dir_all(&self.dir) {
                tracing::debug!(
                    module = "GIT",
                    path = %self.dir.display(),
                    error = %err,
                    "Failed to remove temporary GIT_INDEX_FILE directory"
                );
            }
        }
    }
}

/// Sanitizes an arbitrary conversation or checkpoint identifier into a safe single Git ref segment.
pub(crate) fn sanitize_ref_segment(raw: &str) -> String {
    let mut cleaned: String = raw
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    while cleaned.contains("..") {
        cleaned = cleaned.replace("..", "-");
    }
    let trimmed = cleaned.trim_matches('.').trim_matches('-');
    let mut segment = if trimmed.is_empty() {
        "default".to_string()
    } else {
        trimmed.chars().take(64).collect()
    };
    if segment.ends_with(".lock") {
        segment.push_str("_ref");
    }
    segment
}

/// Parses an optional 1-based turn index from a checkpoint label (e.g. `"Turn 3"` or `"turn:3"`).
pub fn parse_turn_index_from_label(label: &str) -> u32 {
    let trimmed = label.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(after) = lower.strip_prefix("turn ") {
        after
    } else if let Some(after) = lower.strip_prefix("turn:") {
        after
    } else if let Some(after) = lower.strip_prefix("auto:turn:") {
        after
    } else {
        return 0;
    };
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    match digits.parse::<u32>() {
        Ok(n) => n,
        Err(_err) => 0,
    }
}

pub(crate) async fn resolve_git_dir(dir: &Path) -> AppResult<PathBuf> {
    let (code, out, err) = run_git(dir, &["rev-parse", "--git-dir"]).await?;
    if code != 0 {
        return Err(AppError::coded(
            "GIT-008",
            ErrorClass::Transient,
            format!("git rev-parse --git-dir failed: {}", err.trim()),
        ));
    }
    let raw = out.trim();
    if Path::new(raw).is_absolute() {
        Ok(PathBuf::from(raw))
    } else {
        Ok(dir.join(raw))
    }
}

/// True only for a real unborn branch: HEAD is a symbolic ref to a branch that does not exist yet
/// (`show-ref --verify` exit 1, i.e. missing rather than broken). A broken ref, a detached HEAD
/// that does not resolve, or a git failure is not unborn.
async fn head_is_unborn(dir: &Path) -> AppResult<bool> {
    let (sym_code, sym_out, _sym_err) = run_git(dir, &["symbolic-ref", "-q", "HEAD"]).await?;
    let branch_ref = sym_out.trim();
    if sym_code != 0 || branch_ref.is_empty() {
        return Ok(false);
    }
    let (show_code, _, _) =
        run_git(dir, &["show-ref", "--verify", "--quiet", branch_ref]).await?;
    Ok(show_code == 1)
}

/// Captures `(HEAD SHA or None for an unborn branch, optional user .git/index SHA-256)` for
/// invariant verification. Any other failure to resolve HEAD is an error.
pub(crate) async fn capture_head_and_index_state(
    dir: &Path,
) -> AppResult<(Option<String>, Option<String>)> {
    let (head_code, head_out, head_err) =
        run_git(dir, &["rev-parse", "--verify", "HEAD^{commit}"]).await?;
    let head_sha = match (head_code, head_out.trim()) {
        (0, sha) if !sha.is_empty() => Some(sha.to_string()),
        _ if head_is_unborn(dir).await? => None,
        _ => {
            return Err(AppError::coded(
                "GIT-008",
                ErrorClass::Transient,
                format!(
                    "Cannot read HEAD: the repository has commits or a broken branch reference, but HEAD does not resolve to a commit ({})",
                    head_err.trim()
                ),
            ))
        }
    };

    let git_dir = resolve_git_dir(dir).await?;
    let real_index = git_dir.join("index");
    let index_sha = if real_index.is_file() {
        let bytes = fs::read(&real_index).map_err(|err| {
            AppError::coded(
                "GIT-008",
                ErrorClass::Transient,
                format!("Failed to read user .git/index for invariant check: {err}"),
            )
        })?;
        Some(sha256_hex(&bytes))
    } else {
        None
    };

    Ok((head_sha, index_sha))
}

/// Asserts that `HEAD` SHA and user `.git/index` SHA-256 did not change across an operation.
pub(crate) async fn assert_head_and_index_unchanged(
    dir: &Path,
    before_head: Option<&str>,
    before_index_sha: Option<&str>,
    op_name: &str,
) -> AppResult<()> {
    let (after_head, after_index_sha) = capture_head_and_index_state(dir).await?;
    if before_head != after_head.as_deref() || before_index_sha != after_index_sha.as_deref() {
        return Err(AppError::bug(
            "GIT-019",
            format!(
                "Checkpoint invariant violated during {op_name}: HEAD or user .git/index was mutated (HEAD {:?} -> {:?}, index {:?} -> {:?})",
                before_head, after_head, before_index_sha, after_index_sha
            ),
            file!(),
            line!(),
        ));
    }
    Ok(())
}

/// Snapshots the current working tree (tracked + untracked, excluding `.gitignore`d files and
/// `.worktrees`) into a Git tree object using an isolated temporary `GIT_INDEX_FILE` cleaned on drop.
pub(crate) async fn capture_working_tree_oid(
    dir: &Path,
    base_head: Option<&str>,
) -> AppResult<String> {
    let tmp_dir = TempIndexDir::create("git-cp")?;
    let env_pair = [("GIT_INDEX_FILE", tmp_dir.index_os_str())];

    if let Some(head_sha) = base_head {
        let (rt_code, _, rt_err) = run_git_with_env(dir, &["read-tree", head_sha], &env_pair).await?;
        if rt_code != 0 {
            return Err(AppError::coded(
                "GIT-008",
                ErrorClass::Transient,
                format!("git read-tree on temp index failed: {}", rt_err.trim()),
            ));
        }
    }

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
    Ok(tree_out.trim().to_string())
}

/// Captures a non-destructive checkpoint anchored at
/// `refs/noexp/checkpoints/<conv_id>/<turn_idx>/<checkpoint_id>` without moving `HEAD`
/// or mutating `.git/index`.
pub async fn create_turn_checkpoint(
    conversation_id: &str,
    cwd: &str,
    turn_idx: u32,
    label: &str,
) -> AppResult<GitCheckpoint> {
    let dir = require_existing_dir(cwd, "Checkpoint cwd")?;
    // WS-01: a folder whose Git was just initialized has no commit yet; its checkpoint is a
    // parentless snapshot commit, so a plain folder gets per-turn checkpoints right after init.
    let (head_opt, index_before) = capture_head_and_index_state(&dir).await?;

    let (st_code, st_out, st_err) = run_git(
        &dir,
        &[
            "--no-optional-locks",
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
            "GIT-008",
            ErrorClass::Transient,
            format!("git status failed during checkpoint: {}", st_err.trim()),
        ));
    }
    let files_changed = parse_porcelain_paths(&st_out).len() as u32;

    let cp_id = Uuid::new_v4().to_string();
    let clean_label = if label.trim().is_empty() {
        if turn_idx > 0 {
            format!("Turn {turn_idx}")
        } else {
            "Turn checkpoint".to_string()
        }
    } else {
        label.trim().to_string()
    };

    let tree_sha = capture_working_tree_oid(&dir, head_opt.as_deref()).await?;
    let unchanged_head = match &head_opt {
        Some(head_sha) => {
            let (ht_code, ht_out, ht_err) = run_git(&dir, &["rev-parse", "HEAD^{tree}"]).await?;
            if ht_code != 0 {
                return Err(AppError::coded(
                    "GIT-008",
                    ErrorClass::Transient,
                    format!("git rev-parse HEAD^{{tree}} failed: {}", ht_err.trim()),
                ));
            }
            (ht_out.trim() == tree_sha).then(|| head_sha.clone())
        }
        None => None,
    };

    let snapshot_sha = if let Some(head_sha) = unchanged_head {
        head_sha
    } else {
        let commit_msg = format!("noexp checkpoint: {clean_label}");
        let author_env = [
            ("GIT_AUTHOR_NAME", OsStr::new("noexp")),
            ("GIT_AUTHOR_EMAIL", OsStr::new("checkpoint@noexp.local")),
            ("GIT_COMMITTER_NAME", OsStr::new("noexp")),
            ("GIT_COMMITTER_EMAIL", OsStr::new("checkpoint@noexp.local")),
        ];
        let mut commit_args = vec!["commit-tree", tree_sha.as_str()];
        if let Some(head_sha) = head_opt.as_deref() {
            commit_args.extend(["-p", head_sha]);
        }
        commit_args.extend(["-m", commit_msg.as_str()]);
        let (commit_code, commit_out, commit_err) =
            run_git_with_env(&dir, &commit_args, &author_env).await?;
        if commit_code != 0 {
            return Err(AppError::coded(
                "GIT-008",
                ErrorClass::Transient,
                format!("git commit-tree failed: {}", commit_err.trim()),
            ));
        }
        commit_out.trim().to_string()
    };

    let conv_seg = sanitize_ref_segment(conversation_id);
    let cp_seg = sanitize_ref_segment(&cp_id);
    let anchor_ref = format!("{CHECKPOINT_REF_ROOT}{conv_seg}/{turn_idx}/{cp_seg}");
    let (ref_code, _, ref_err) =
        run_git(&dir, &["update-ref", &anchor_ref, &snapshot_sha]).await?;
    if ref_code != 0 {
        return Err(AppError::coded(
            "GIT-009",
            ErrorClass::Transient,
            format!("Failed to anchor checkpoint ref '{anchor_ref}': {}", ref_err.trim()),
        ));
    }

    assert_head_and_index_unchanged(
        &dir,
        head_opt.as_deref(),
        index_before.as_deref(),
        "create_checkpoint",
    )
    .await?;

    Ok(GitCheckpoint {
        id: cp_id,
        conversation_id: conversation_id.to_string(),
        label: clean_label,
        snapshot_ref: snapshot_sha,
        files_changed,
        created_at: Utc::now().to_rfc3339(),
    })
}

/// Captures a checkpoint using `create_turn_checkpoint` (deriving `turn_idx` from label if present).
pub async fn create_checkpoint(
    conversation_id: &str,
    cwd: &str,
    label: &str,
) -> AppResult<GitCheckpoint> {
    let turn_idx = parse_turn_index_from_label(label);
    create_turn_checkpoint(conversation_id, cwd, turn_idx, label).await
}

fn remove_file_and_empty_parents(root: &Path, rel: &str) -> AppResult<bool> {
    let target = root.join(rel);
    let meta = match fs::symlink_metadata(&target) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => {
            return Err(AppError::coded(
                "GIT-011",
                ErrorClass::Transient,
                format!("Failed to inspect '{rel}' during rollback: {err}"),
            ));
        }
    };
    if !(meta.is_file() || meta.file_type().is_symlink()) {
        return Ok(false);
    }
    fs::remove_file(&target).map_err(|err| {
        AppError::coded(
            "GIT-011",
            ErrorClass::Transient,
            format!("Failed to remove post-checkpoint file '{rel}': {err}"),
        )
    })?;

    // Prune newly emptied parent directories strictly inside `root`.
    let mut cur = target.parent();
    while let Some(parent) = cur {
        if parent == root || !parent.starts_with(root) {
            break;
        }
        match fs::remove_dir(parent) {
            Ok(()) => {
                cur = parent.parent();
            }
            Err(_non_empty_or_busy) => break,
        }
    }
    Ok(true)
}

/// Restores the working tree byte-for-byte to `snapshot_ref` using a temporary `GIT_INDEX_FILE`
/// (`read-tree` + `checkout-index --all --force`) and removes files added since the checkpoint,
/// leaving `HEAD` and the user's real `.git/index` completely untouched.
pub async fn rollback_checkpoint(cwd: &str, snapshot_ref: &str) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Rollback cwd")?;
    let clean_ref = validate_snapshot_ref(snapshot_ref)?;
    let (head_before, index_before) = capture_head_and_index_state(&dir).await?;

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

    let (cur_code, cur_out, cur_err) = run_git(
        &dir,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            ".",
            ":(exclude).worktrees",
        ],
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

    if !snapshot_files.is_empty() {
        let tmp_dir = TempIndexDir::create("git-rb")?;
        let env_pair = [("GIT_INDEX_FILE", tmp_dir.index_os_str())];

        let (rt_code, _, rt_err) =
            run_git_with_env(&dir, &["read-tree", &commit_sha], &env_pair).await?;
        if rt_code != 0 {
            return Err(AppError::coded(
                "GIT-011",
                ErrorClass::Transient,
                format!("git read-tree snapshot failed: {}", rt_err.trim()),
            ));
        }
        let (co_code, _, co_err) =
            run_git_with_env(&dir, &["checkout-index", "--all", "--force"], &env_pair).await?;
        if co_code != 0 {
            return Err(AppError::coded(
                "GIT-011",
                ErrorClass::Transient,
                format!("git checkout-index snapshot failed: {}", co_err.trim()),
            ));
        }
    }

    let mut removed_extra: u32 = 0;
    for rel in current_files {
        if snapshot_files.contains(&rel) || !is_safe_repo_relative_path(&rel) {
            continue;
        }
        if remove_file_and_empty_parents(&dir, &rel)? {
            removed_extra = removed_extra.saturating_add(1);
        }
    }

    assert_head_and_index_unchanged(
        &dir,
        head_before.as_deref(),
        index_before.as_deref(),
        "rollback_checkpoint",
    )
    .await?;

    let short_sha: String = commit_sha.chars().take(10).collect();
    Ok(format!(
        "Rolled back workspace to checkpoint {short_sha} (restored {} snapshot file(s), removed {removed_extra} extra file(s))",
        snapshot_files.len()
    ))
}

/// Reverts a single file in the working tree to its exact state in `snapshot_ref` (or removes it
/// if it did not exist at the checkpoint), leaving `HEAD` and `.git/index` untouched.
pub async fn revert_file_to_checkpoint(
    cwd: &str,
    snapshot_ref: &str,
    file_path: &str,
) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Single-file revert cwd")?;
    let clean_ref = validate_snapshot_ref(snapshot_ref)?;
    let clean_path = kernel::normalize_path_separators(file_path.trim());
    if !is_safe_repo_relative_path(&clean_path) {
        return Err(AppError::InvalidInput(format!(
            "Invalid or unsafe file path for revert: '{file_path}'"
        )));
    }
    let (head_before, index_before) = capture_head_and_index_state(&dir).await?;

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

    let (ls_code, ls_out, ls_err) = run_git(
        &dir,
        &["ls-tree", "-z", "--name-only", &commit_sha, "--", &clean_path],
    )
    .await?;
    if ls_code != 0 {
        return Err(AppError::coded(
            "GIT-010",
            ErrorClass::Transient,
            format!("git ls-tree for '{clean_path}' failed: {}", ls_err.trim()),
        ));
    }

    let exists_in_snapshot = ls_out.split('\0').any(|entry| entry == clean_path);
    let summary = if exists_in_snapshot {
        let tmp_dir = TempIndexDir::create("git-rv")?;
        let env_pair = [("GIT_INDEX_FILE", tmp_dir.index_os_str())];

        let (rt_code, _, rt_err) =
            run_git_with_env(&dir, &["read-tree", &commit_sha], &env_pair).await?;
        if rt_code != 0 {
            return Err(AppError::coded(
                "GIT-011",
                ErrorClass::Transient,
                format!("git read-tree failed for single-file revert: {}", rt_err.trim()),
            ));
        }
        let (co_code, _, co_err) = run_git_with_env(
            &dir,
            &["checkout-index", "--force", "--", &clean_path],
            &env_pair,
        )
        .await?;
        if co_code != 0 {
            return Err(AppError::coded(
                "GIT-011",
                ErrorClass::Transient,
                format!(
                    "git checkout-index failed for '{clean_path}': {}",
                    co_err.trim()
                ),
            ));
        }
        format!("Reverted '{clean_path}' to checkpoint {}", &commit_sha[..commit_sha.len().min(10)])
    } else {
        let removed = remove_file_and_empty_parents(&dir, &clean_path)?;
        if removed {
            format!(
                "Removed '{clean_path}' (added after checkpoint {})",
                &commit_sha[..commit_sha.len().min(10)]
            )
        } else {
            format!(
                "File '{clean_path}' was already absent (matches checkpoint {})",
                &commit_sha[..commit_sha.len().min(10)]
            )
        }
    };

    assert_head_and_index_unchanged(
        &dir,
        head_before.as_deref(),
        index_before.as_deref(),
        "revert_file_to_checkpoint",
    )
    .await?;

    Ok(summary)
}

/// Deletes all `refs/noexp/checkpoints/<conv_id>/*` refs for a deleted conversation.
pub async fn delete_conversation_checkpoints(cwd: &str, conversation_id: &str) -> AppResult<u32> {
    let dir = require_existing_dir(cwd, "Delete checkpoints cwd")?;
    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Ok(0);
    }

    let conv_seg = sanitize_ref_segment(conversation_id);
    let prefix = format!("{CHECKPOINT_REF_ROOT}{conv_seg}/");
    let (code, out, err) =
        run_git(&dir, &["for-each-ref", "--format=%(refname)", &prefix]).await?;
    if code != 0 {
        return Err(AppError::coded(
            "GIT-016",
            ErrorClass::Transient,
            format!("Failed to list conversation checkpoint refs: {}", err.trim()),
        ));
    }

    let mut deleted: u32 = 0;
    for refname in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (d_code, _, d_err) = run_git(&dir, &["update-ref", "-d", refname]).await?;
        if d_code != 0 {
            return Err(AppError::coded(
                "GIT-016",
                ErrorClass::Transient,
                format!("Failed to delete checkpoint ref '{refname}': {}", d_err.trim()),
            ));
        }
        deleted = deleted.saturating_add(1);
    }
    Ok(deleted)
}

/// U13 one-time migration: migrates legacy `refs/noexp-checkpoints/<id>` refs to
/// `refs/noexp/checkpoints/<conv>/<turn>/<id>` using stored checkpoint metadata.
/// On any failure, leaves the legacy ref intact, logs `GIT-015`, and returns an error.
pub async fn migrate_legacy_checkpoints(
    cwd: &str,
    checkpoints: &[GitCheckpoint],
) -> AppResult<u32> {
    if checkpoints.is_empty() {
        return Ok(0);
    }
    let dir = require_existing_dir(cwd, "Migrate checkpoints cwd")?;
    let (inside_code, inside_out, _) =
        run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
    if inside_code != 0 || inside_out.trim() != "true" {
        return Ok(0);
    }

    let (code, out, err) = run_git(
        &dir,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            LEGACY_CHECKPOINT_REF_PREFIX,
        ],
    )
    .await?;
    if code != 0 {
        return Err(AppError::coded(
            "GIT-015",
            ErrorClass::Transient,
            format!("Failed to inspect legacy checkpoint refs: {}", err.trim()),
        ));
    }

    let mut migrated: u32 = 0;
    for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((legacy_ref, sha)) = line.split_once(' ') else {
            continue;
        };
        let Some(legacy_id) = legacy_ref.strip_prefix(LEGACY_CHECKPOINT_REF_PREFIX) else {
            continue;
        };
        let Some(cp) = checkpoints
            .iter()
            .find(|c| c.id == legacy_id || c.snapshot_ref == sha)
        else {
            continue;
        };

        let conv_seg = sanitize_ref_segment(&cp.conversation_id);
        let cp_seg = sanitize_ref_segment(&cp.id);
        let turn_idx = parse_turn_index_from_label(&cp.label);
        let target_ref = format!("{CHECKPOINT_REF_ROOT}{conv_seg}/{turn_idx}/{cp_seg}");

        // Step 1: Create new ref first. On failure, legacy ref remains untouched.
        let (u_code, _, u_err) = run_git(&dir, &["update-ref", &target_ref, sha]).await?;
        if u_code != 0 {
            let msg = format!(
                "U13 checkpoint migration failed creating '{target_ref}' (legacy ref '{legacy_ref}' kept intact): {}",
                u_err.trim()
            );
            tracing::error!(module = "GIT", code = "GIT-015", legacy_ref, target_ref, "{msg}");
            return Err(AppError::coded("GIT-015", ErrorClass::Transient, msg));
        }

        // Step 2: Verify new ref resolves before deleting legacy ref.
        let (v_code, v_out, v_err) = run_git(&dir, &["rev-parse", "--verify", &target_ref]).await?;
        if v_code != 0 || v_out.trim() != sha {
            let msg = format!(
                "U13 checkpoint migration verification failed for '{target_ref}' (legacy ref '{legacy_ref}' kept intact): {}",
                v_err.trim()
            );
            tracing::error!(module = "GIT", code = "GIT-015", legacy_ref, target_ref, "{msg}");
            return Err(AppError::coded("GIT-015", ErrorClass::Transient, msg));
        }

        // Step 3: Remove legacy ref.
        let (d_code, _, d_err) = run_git(&dir, &["update-ref", "-d", legacy_ref]).await?;
        if d_code != 0 {
            let msg = format!(
                "U13 checkpoint migration created '{target_ref}' but failed deleting legacy ref '{legacy_ref}': {}",
                d_err.trim()
            );
            tracing::error!(module = "GIT", code = "GIT-015", legacy_ref, target_ref, "{msg}");
            return Err(AppError::coded("GIT-015", ErrorClass::Transient, msg));
        }
        migrated = migrated.saturating_add(1);
    }

    Ok(migrated)
}
