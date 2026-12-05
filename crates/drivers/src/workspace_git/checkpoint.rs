//! 职责：提供 R3 非破坏性临时索引 Git 检查点创建、精确回滚、单文件还原与会话引用清理。
//! 边界与依赖：归属 `crates/drivers/src/workspace_git`，仅调用本地 `git` 管道原语（`OnceLock` 缓存二进制路径）。
//! 核心不变量/约束：每次检查点创建、回滚与单文件还原前后严格校验 `HEAD` 与用户 `.git/index` SHA-256 未变，违者立即以 `GIT-019` 失败。

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::Utc;
use uuid::Uuid;

use kernel::{sha256_hex, AppError, AppResult, ErrorClass, GitCheckpoint};

use crate::process::{self, ProcessError, ProcessSpec, RunLimits};
use crate::workspace_git::{
    is_safe_repo_relative_path, require_existing_dir, validate_snapshot_ref,
};

pub fn checkpoint_ref(conversation_id: &str, turn: u32, checkpoint_id: &str) -> String {
    format!(
        "{CHECKPOINT_REF_ROOT}{}/{turn}/{}",
        sanitize_ref_segment(conversation_id),
        sanitize_ref_segment(checkpoint_id)
    )
}

pub const CHECKPOINT_REF_ROOT: &str = "refs/noexp/checkpoints/";

const CP_GIT_TIMEOUT: Duration = Duration::from_secs(30);
const CP_GIT_MAX_OUTPUT_BYTES: usize = 256 * 1024 * 1024;

static CACHED_GIT_BINARY: OnceLock<String> = OnceLock::new();

pub(crate) fn cached_git_binary() -> &'static str {
    CACHED_GIT_BINARY.get_or_init(super::resolve_git_binary)
}

fn cp_err(code: &'static str, msg: impl Into<String>) -> AppError {
    AppError::coded(code, ErrorClass::Transient, msg.into())
}

async fn run_cp_git(
    cwd: &Path,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
) -> AppResult<(i32, String, String)> {
    let git_bin = cached_git_binary();
    let mut spec = ProcessSpec::new(git_bin)
        .current_dir(cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    for (k, v) in extra_env {
        spec = spec.env(k, v);
    }
    let limits = RunLimits::new(Some(CP_GIT_TIMEOUT)).max_output_bytes(CP_GIT_MAX_OUTPUT_BYTES);
    let output = process::output(spec, limits)
        .await
        .map_err(|err| match err {
            ProcessError::Spawn { .. } => AppError::coded(
                "GIT-035",
                ErrorClass::UserFixable,
                format!("Failed to launch git binary '{git_bin}' for checkpoint: {err}"),
            ),
            ProcessError::TimedOut { .. } => cp_err(
                "GIT-031",
                format!(
                    "Checkpoint git {:?} timed out after {}s",
                    args,
                    CP_GIT_TIMEOUT.as_secs()
                ),
            ),
            ProcessError::Truncated { limit, .. } => AppError::coded(
                "GIT-032",
                ErrorClass::UserFixable,
                format!(
                    "Checkpoint git {:?} exceeded {limit}-byte output limit",
                    args
                ),
            ),
            other => cp_err(
                "GIT-033",
                format!("Checkpoint git {:?} wait failed: {other}", args),
            ),
        })?;
    Ok((
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

async fn run_cp_git_ok(
    cwd: &Path,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
    err_code: &'static str,
    label: &str,
) -> AppResult<String> {
    let (code, out, err) = run_cp_git(cwd, args, extra_env).await?;
    if code != 0 {
        return Err(cp_err(err_code, format!("{label}: {}", err.trim())));
    }
    Ok(out)
}

/// RAII temporary directory holding an isolated `GIT_INDEX_FILE`, always removed on drop.
pub(crate) struct TempIndexDir {
    dir: PathBuf,
    index_path: PathBuf,
}

impl TempIndexDir {
    pub(crate) fn create(prefix: &str) -> AppResult<Self> {
        let dir = std::env::temp_dir().join(format!("noexp-{prefix}-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).map_err(|err| {
            cp_err(
                "GIT-008",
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
                tracing::warn!(
                    module = "GIT",
                    code = "GIT-034",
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
    let lower = label.trim().to_ascii_lowercase();
    let Some(after) = lower
        .strip_prefix("turn ")
        .or_else(|| lower.strip_prefix("turn:"))
        .or_else(|| lower.strip_prefix("auto:turn:"))
    else {
        return 0;
    };
    after
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse::<u32>()
        .unwrap_or(0)
}

fn resolve_rel_path(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

fn resolve_git_dir_fast(dir: &Path) -> Option<PathBuf> {
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let raw = fs::read_to_string(&dot_git).ok()?;
        let resolved = resolve_rel_path(dir, raw.trim().strip_prefix("gitdir:")?);
        if resolved.is_dir() {
            return Some(resolved);
        }
    }
    None
}

pub(crate) async fn resolve_git_dir(dir: &Path) -> AppResult<PathBuf> {
    if let Some(found) = resolve_git_dir_fast(dir) {
        return Ok(found);
    }
    let out = run_cp_git_ok(
        dir,
        &["rev-parse", "--git-dir"],
        &[],
        "GIT-008",
        "git rev-parse --git-dir failed",
    )
    .await?;
    Ok(resolve_rel_path(dir, &out))
}

async fn head_is_unborn(dir: &Path) -> AppResult<bool> {
    let (sym_code, sym_out, _) = run_cp_git(dir, &["symbolic-ref", "-q", "HEAD"], &[]).await?;
    let branch_ref = sym_out.trim();
    if sym_code != 0 || branch_ref.is_empty() {
        return Ok(false);
    }
    let (show_code, _, _) =
        run_cp_git(dir, &["show-ref", "--verify", "--quiet", branch_ref], &[]).await?;
    Ok(show_code == 1)
}

struct RepoStateSnapshot {
    head_sha: Option<String>,
    head_tree: Option<String>,
    index_bytes: Option<Vec<u8>>,
    index_sha: Option<String>,
}

fn read_index_bytes_and_sha(git_dir: &Path) -> AppResult<(Option<Vec<u8>>, Option<String>)> {
    let real_index = git_dir.join("index");
    if !real_index.is_file() {
        return Ok((None, None));
    }
    let bytes = fs::read(&real_index)
        .map_err(|err| cp_err("GIT-008", format!("Failed to read user .git/index: {err}")))?;
    let sha = sha256_hex(&bytes);
    Ok((Some(bytes), Some(sha)))
}

async fn capture_repo_state(dir: &Path) -> AppResult<RepoStateSnapshot> {
    let (code, out, err) = run_cp_git(
        dir,
        &["rev-parse", "--git-dir", "HEAD^{commit}", "HEAD^{tree}"],
        &[],
    )
    .await?;
    if code == 0 {
        let mut lines = out.lines().map(str::trim).filter(|l| !l.is_empty());
        if let (Some(raw_gd), Some(h_sha), Some(t_sha)) = (lines.next(), lines.next(), lines.next())
        {
            let (index_bytes, index_sha) =
                read_index_bytes_and_sha(&resolve_rel_path(dir, raw_gd))?;
            return Ok(RepoStateSnapshot {
                head_sha: Some(h_sha.to_owned()),
                head_tree: Some(t_sha.to_owned()),
                index_bytes,
                index_sha,
            });
        }
    }
    let git_dir = resolve_git_dir(dir).await?;
    if head_is_unborn(dir).await? {
        let (index_bytes, index_sha) = read_index_bytes_and_sha(&git_dir)?;
        return Ok(RepoStateSnapshot {
            head_sha: None,
            head_tree: None,
            index_bytes,
            index_sha,
        });
    }
    Err(cp_err(
        "GIT-008",
        format!("Cannot read HEAD: repository has commits or a broken branch reference, but HEAD does not resolve ({})", err.trim()),
    ))
}

pub(crate) async fn capture_head_and_index_state(
    dir: &Path,
) -> AppResult<(Option<String>, Option<String>)> {
    let snap = capture_repo_state(dir).await?;
    Ok((snap.head_sha, snap.index_sha))
}

fn try_read_loose_head_fast(git_dir: &Path) -> Option<Option<String>> {
    let trimmed = fs::read_to_string(git_dir.join("HEAD"))
        .ok()?
        .trim()
        .to_owned();
    if let Some(sym) = trimmed.strip_prefix("ref:") {
        let common_dir = fs::read_to_string(git_dir.join("commondir"))
            .ok()
            .map(|s| resolve_rel_path(git_dir, &s))
            .unwrap_or_else(|| git_dir.to_path_buf());
        let ref_file = common_dir.join(sym.trim());
        if ref_file.is_file() {
            let sha = fs::read_to_string(ref_file).ok()?.trim().to_owned();
            return (sha.len() >= 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
                .then_some(Some(sha));
        }
        return (!common_dir.join("packed-refs").exists()).then_some(None);
    }
    (trimmed.len() >= 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Some(trimmed))
}

pub(crate) async fn assert_head_and_index_unchanged(
    dir: &Path,
    before_head: Option<&str>,
    before_index_sha: Option<&str>,
    op_name: &str,
) -> AppResult<()> {
    let (after_head, after_index_sha) = match resolve_git_dir_fast(dir)
        .and_then(|gd| try_read_loose_head_fast(&gd).map(|fh| (gd, fh)))
    {
        Some((gd, fast_head)) => (fast_head, read_index_bytes_and_sha(&gd)?.1),
        None => capture_head_and_index_state(dir).await?,
    };
    if before_head != after_head.as_deref() || before_index_sha != after_index_sha.as_deref() {
        return Err(AppError::bug(
            "GIT-019",
            format!(
                "Checkpoint invariant violated during {op_name}: HEAD or user .git/index was mutated (HEAD {before_head:?} -> {after_head:?}, index {before_index_sha:?} -> {after_index_sha:?})"
            ),
            file!(),
            line!(),
        ));
    }
    Ok(())
}

async fn capture_working_tree_oid_seeded(
    dir: &Path,
    base_head: Option<&str>,
    seed_index_bytes: Option<&[u8]>,
) -> AppResult<String> {
    let tmp_dir = TempIndexDir::create("git-cp")?;
    let env_pair = [("GIT_INDEX_FILE", tmp_dir.index_os_str())];
    let seeded = seed_index_bytes
        .filter(|b| {
            b.len() >= 32 && b.starts_with(b"DIRC") && !b.windows(11).any(|w| w == b".worktrees/")
        })
        .is_some_and(|bytes| fs::write(&tmp_dir.index_path, bytes).is_ok());
    if !seeded {
        if let Some(head_sha) = base_head {
            run_cp_git_ok(
                dir,
                &["read-tree", head_sha],
                &env_pair,
                "GIT-008",
                "git read-tree on temp index failed",
            )
            .await?;
        }
    }
    run_cp_git_ok(
        dir,
        &["add", "-A", "--", ".", ":(exclude).worktrees"],
        &env_pair,
        "GIT-008",
        "git add -A on temp index failed",
    )
    .await?;
    let tree_out = run_cp_git_ok(
        dir,
        &["write-tree"],
        &env_pair,
        "GIT-008",
        "git write-tree failed",
    )
    .await?;
    Ok(tree_out.trim().to_string())
}

pub(crate) async fn capture_working_tree_oid(
    dir: &Path,
    base_head: Option<&str>,
) -> AppResult<String> {
    let seed = resolve_git_dir_fast(dir).and_then(|gd| fs::read(gd.join("index")).ok());
    capture_working_tree_oid_seeded(dir, base_head, seed.as_deref()).await
}

pub async fn create_turn_checkpoint(
    conversation_id: &str,
    cwd: &str,
    turn_idx: u32,
    label: &str,
) -> AppResult<GitCheckpoint> {
    let dir = require_existing_dir(cwd, "Checkpoint cwd")?;
    let state = capture_repo_state(&dir).await?;
    let (head_opt, index_before) = (state.head_sha, state.index_sha);
    let cp_id = Uuid::new_v4().to_string();
    let clean_label = match label.trim() {
        "" if turn_idx > 0 => format!("Turn {turn_idx}"),
        "" => "Turn checkpoint".to_string(),
        other => other.to_string(),
    };
    let tree_sha =
        capture_working_tree_oid_seeded(&dir, head_opt.as_deref(), state.index_bytes.as_deref())
            .await?;
    let unchanged_head = head_opt
        .as_ref()
        .filter(|_| state.head_tree.as_deref() == Some(tree_sha.as_str()))
        .cloned();

    let (snapshot_sha, files_changed) = if let Some(head_sha) = unchanged_head {
        (head_sha, 0_u32)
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
        let count_fut = async {
            let args: Vec<&str> = match state.head_tree.as_deref() {
                Some(ht) => vec![
                    "diff-tree",
                    "-r",
                    "-z",
                    "--name-only",
                    ht,
                    tree_sha.as_str(),
                ],
                None => vec!["ls-tree", "-r", "-z", "--name-only", tree_sha.as_str()],
            };
            let out = run_cp_git_ok(
                &dir,
                &args,
                &[],
                "GIT-008",
                "git tree diff failed during checkpoint",
            )
            .await?;
            Ok::<u32, AppError>(out.split('\0').filter(|s| !s.is_empty()).count() as u32)
        };
        let (commit_res, count_res) = tokio::join!(
            run_cp_git_ok(
                &dir,
                &commit_args,
                &author_env,
                "GIT-008",
                "git commit-tree failed"
            ),
            count_fut,
        );
        (commit_res?.trim().to_string(), count_res?)
    };

    let anchor_ref = checkpoint_ref(conversation_id, turn_idx, &cp_id);
    run_cp_git_ok(
        &dir,
        &["update-ref", &anchor_ref, &snapshot_sha],
        &[],
        "GIT-009",
        &format!("git update-ref '{anchor_ref}' failed"),
    )
    .await?;
    assert_head_and_index_unchanged(
        &dir,
        head_opt.as_deref(),
        index_before.as_deref(),
        "create_turn_checkpoint",
    )
    .await?;

    Ok(GitCheckpoint {
        id: cp_id,
        conversation_id: conversation_id.to_string(),
        label: clean_label,
        snapshot_ref: snapshot_sha,
        created_at: Utc::now().to_rfc3339(),
        files_changed,
    })
}

pub async fn create_checkpoint(
    conversation_id: &str,
    cwd: &str,
    label: &str,
) -> AppResult<GitCheckpoint> {
    create_turn_checkpoint(
        conversation_id,
        cwd,
        parse_turn_index_from_label(label),
        label,
    )
    .await
}

fn remove_file_and_empty_parents(root: &Path, rel: &str) -> AppResult<bool> {
    let target = root.join(rel);
    let meta = match fs::symlink_metadata(&target) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => {
            return Err(cp_err(
                "GIT-011",
                format!("Failed to inspect '{rel}' during rollback: {err}"),
            ))
        }
    };
    if !(meta.is_file() || meta.file_type().is_symlink()) {
        return Ok(false);
    }
    fs::remove_file(&target).map_err(|err| {
        cp_err(
            "GIT-011",
            format!("Failed to remove post-checkpoint file '{rel}': {err}"),
        )
    })?;
    let mut cur = target.parent();
    while let Some(parent) = cur {
        if parent == root || fs::remove_dir(parent).is_err() {
            break;
        }
        cur = parent.parent();
    }
    Ok(true)
}

async fn resolve_snapshot_commit(dir: &Path, snapshot_ref: &str) -> AppResult<String> {
    let clean_ref = validate_snapshot_ref(snapshot_ref)?;
    let verify_spec = format!("{clean_ref}^{{commit}}");
    let (code, out, err) = run_cp_git(dir, &["rev-parse", "--verify", &verify_spec], &[]).await?;
    if code != 0 {
        return Err(AppError::NotFound(format!(
            "Checkpoint snapshot ref not found: {clean_ref} ({})",
            err.trim()
        )));
    }
    Ok(out.trim().to_string())
}

async fn checkout_from_temp_index(
    dir: &Path,
    prefix: &str,
    commit_sha: &str,
    checkout_args: &[&str],
) -> AppResult<()> {
    let tmp_dir = TempIndexDir::create(prefix)?;
    let env_pair = [("GIT_INDEX_FILE", tmp_dir.index_os_str())];
    run_cp_git_ok(
        dir,
        &["read-tree", commit_sha],
        &env_pair,
        "GIT-011",
        "git read-tree snapshot failed",
    )
    .await?;
    run_cp_git_ok(
        dir,
        checkout_args,
        &env_pair,
        "GIT-011",
        "git checkout-index snapshot failed",
    )
    .await?;
    Ok(())
}

pub async fn rollback_checkpoint(cwd: &str, snapshot_ref: &str) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Rollback cwd")?;
    let commit_sha = resolve_snapshot_commit(&dir, snapshot_ref).await?;
    let (head_before, index_before) = capture_head_and_index_state(&dir).await?;

    let ls_args = ["ls-tree", "-r", "-z", "--name-only", &commit_sha];
    let cur_args = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
        ".",
        ":(exclude).worktrees",
    ];
    let (ls_res, cur_res) = tokio::join!(
        run_cp_git_ok(&dir, &ls_args, &[], "GIT-010", "git ls-tree failed"),
        run_cp_git_ok(&dir, &cur_args, &[], "GIT-010", "git ls-files failed"),
    );
    let snapshot_files: HashSet<String> = ls_res?
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let current_files: Vec<String> = cur_res?
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();

    if !snapshot_files.is_empty() {
        checkout_from_temp_index(
            &dir,
            "git-rb",
            &commit_sha,
            &["checkout-index", "--all", "--force"],
        )
        .await?;
    }
    let mut removed_extra: u32 = 0;
    for rel in current_files {
        if !snapshot_files.contains(&rel)
            && is_safe_repo_relative_path(&rel)
            && remove_file_and_empty_parents(&dir, &rel)?
        {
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

pub async fn revert_file_to_checkpoint(
    cwd: &str,
    snapshot_ref: &str,
    file_path: &str,
) -> AppResult<String> {
    let dir = require_existing_dir(cwd, "Single-file revert cwd")?;
    let clean_path = kernel::normalize_path_separators(file_path.trim());
    if !is_safe_repo_relative_path(&clean_path) {
        return Err(AppError::InvalidInput(format!(
            "Invalid or unsafe file path for revert: '{file_path}'"
        )));
    }
    let commit_sha = resolve_snapshot_commit(&dir, snapshot_ref).await?;
    let (head_before, index_before) = capture_head_and_index_state(&dir).await?;
    let ls_out = run_cp_git_ok(
        &dir,
        &[
            "ls-tree",
            "-z",
            "--name-only",
            &commit_sha,
            "--",
            &clean_path,
        ],
        &[],
        "GIT-010",
        &format!("git ls-tree for '{clean_path}' failed"),
    )
    .await?;

    let short = &commit_sha[..commit_sha.len().min(10)];
    let summary = if ls_out.split('\0').any(|entry| entry == clean_path) {
        checkout_from_temp_index(
            &dir,
            "git-rv",
            &commit_sha,
            &["checkout-index", "--force", "--", &clean_path],
        )
        .await?;
        format!("Reverted '{clean_path}' to checkpoint {short}")
    } else if remove_file_and_empty_parents(&dir, &clean_path)? {
        format!("Removed '{clean_path}' (added after checkpoint {short})")
    } else {
        format!("File '{clean_path}' was already absent (matches checkpoint {short})")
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

pub async fn delete_conversation_checkpoints(cwd: &str, conversation_id: &str) -> AppResult<u32> {
    let dir = require_existing_dir(cwd, "Delete checkpoints cwd")?;
    if resolve_git_dir_fast(&dir).is_none() {
        let (inside_code, inside_out, _) =
            run_cp_git(&dir, &["rev-parse", "--is-inside-work-tree"], &[]).await?;
        if inside_code != 0 || inside_out.trim() != "true" {
            return Ok(0);
        }
    }
    let prefix = format!(
        "{CHECKPOINT_REF_ROOT}{}/",
        sanitize_ref_segment(conversation_id)
    );
    let out = run_cp_git_ok(
        &dir,
        &["for-each-ref", "--format=%(refname)", &prefix],
        &[],
        "GIT-016",
        "Failed to list conversation checkpoint refs",
    )
    .await?;
    let mut deleted: u32 = 0;
    for refname in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        run_cp_git_ok(
            &dir,
            &["update-ref", "-d", refname],
            &[],
            "GIT-016",
            &format!("Failed to delete checkpoint ref '{refname}'"),
        )
        .await?;
        deleted = deleted.saturating_add(1);
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_ref_segment_strips_metacharacters_dot_sequences_and_lock_suffix() {
        assert_eq!(sanitize_ref_segment("conv-123"), "conv-123");
        assert_eq!(sanitize_ref_segment("../evil..ref/@{0}"), "evil-ref---0");
        assert_eq!(sanitize_ref_segment("   "), "default");
        assert_eq!(sanitize_ref_segment("head.lock"), "head.lock_ref");
    }

    #[test]
    fn parse_turn_index_extracts_turn_numbers() {
        assert_eq!(parse_turn_index_from_label("Turn 4"), 4);
        assert_eq!(parse_turn_index_from_label("turn:12:checkpoint"), 12);
        assert_eq!(parse_turn_index_from_label("auto:turn:7"), 7);
        assert_eq!(parse_turn_index_from_label("manual snapshot"), 0);
    }
}
