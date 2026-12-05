//! T3 Git Worktree, Diff, and Non-Destructive Turn Checkpoint driver
//! (`crates/drivers/src/workspace_git/mod.rs`).
//!
//! All `git` invocations use pure argument arrays (zero shell interpolation), explicit `--`
//! option terminators, strict branch-name validation, `GIT_TERMINAL_PROMPT=0`, and Windows
//! `\\?\` verbatim path prefix stripping.

pub mod checkpoint;
pub mod commit;
pub mod diff;
mod folder_picker;
pub mod host;
pub mod hunks;
mod snapshot;
pub mod worktree_ops;

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use kernel::{AppError, AppResult, ErrorClass, WorkspaceStatus};

use crate::binary_lookup::path_candidates;
use crate::process::{self, ProcessError, ProcessSpec, RunLimits};
use crate::terminal::strip_verbatim_prefix;

pub use checkpoint::{
    create_checkpoint, create_turn_checkpoint, delete_conversation_checkpoints,
    parse_turn_index_from_label, revert_file_to_checkpoint, rollback_checkpoint,
    CHECKPOINT_REF_ROOT,
};
pub use commit::{git_commit, git_diff_stat_and_patch_for_files, git_push, resolve_push_target};
pub use diff::structured_diff;
pub use host::LocalWorkspaceHost;
pub use worktree_ops::{
    cleanup_orphaned_worktrees_sync, create_worktree_in, git_diff_range,
    list_worktrees_and_branches, merge_worktree_branch, remove_worktree, OrphanCleanupFailure,
    OrphanWorktreeCleanup,
};

const GIT_CMD_TIMEOUT: Duration = Duration::from_secs(30);
/// Per-stream output cap for one git command, above the 64 MiB process default: `git diff`,
/// `git show` and `git cat-file` in a large repository legitimately print more than that
/// before callers trim it (diffs to [`MAX_DIFF_BYTES`]), and an over-cap output fails with
/// `GIT-029` rather than being parsed half-read. 256 MiB bounds the memory one call can take.
const GIT_MAX_OUTPUT_BYTES: usize = 256 * 1024 * 1024;
const MAX_DIFF_BYTES: usize = 512 * 1024;
const MAX_CHANGED_FILES_REPORTED: usize = 200;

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

/// Validates a snapshot commit SHA or `refs/noexp/checkpoints/*` ref before passing to `git`.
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
    if let Some(found) = path_candidates(path_var, &[name])
        .into_iter()
        .find(|c| c.is_file())
    {
        return found.to_string_lossy().into_owned();
    }
    let fallbacks: &[&str] = if is_windows {
        &[
            r"C:\Program Files\Git\cmd\git.exe",
            r"C:\Program Files\Git\bin\git.exe",
        ]
    } else {
        &[
            "/usr/bin/git",
            "/opt/homebrew/bin/git",
            "/usr/local/bin/git",
        ]
    };
    for fb in fallbacks {
        if Path::new(fb).is_file() {
            return (*fb).to_string();
        }
    }
    name.to_string()
}

pub(crate) async fn run_git_with_env(
    cwd: &Path,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
) -> AppResult<(i32, String, String)> {
    run_git_at(cwd, None, args, extra_env).await
}

async fn run_git_at(
    cwd: &Path,
    directory: Option<std::fs::File>,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
) -> AppResult<(i32, String, String)> {
    let output = run_git_output(cwd, directory, args, extra_env).await?;
    Ok((
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

/// Raw process output for callers that must see stdout bytes (Git blobs may not be UTF-8).
async fn run_git_output(
    cwd: &Path,
    directory: Option<std::fs::File>,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
) -> AppResult<std::process::Output> {
    run_git_capped(cwd, directory, args, extra_env, GIT_MAX_OUTPUT_BYTES).await
}

async fn run_git_capped(
    cwd: &Path,
    directory: Option<std::fs::File>,
    args: &[&str],
    extra_env: &[(&str, &OsStr)],
    max_output_bytes: usize,
) -> AppResult<std::process::Output> {
    let git_bin = resolve_git_binary();
    let mut spec = ProcessSpec::new(&git_bin)
        .current_dir_handle(directory, cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    for (k, v) in extra_env {
        spec = spec.env(k, v);
    }

    let limits = RunLimits::new(Some(GIT_CMD_TIMEOUT)).max_output_bytes(max_output_bytes);
    process::output(spec, limits)
        .await
        .map_err(|err| match err {
            ProcessError::Spawn { .. } => AppError::coded(
                "GIT-001",
                ErrorClass::UserFixable,
                format!("Failed to launch git binary '{git_bin}': {err}"),
            ),
            ProcessError::TimedOut { .. } => AppError::coded(
                "GIT-002",
                ErrorClass::Transient,
                format!(
                    "git {:?} timed out after {}s",
                    args,
                    GIT_CMD_TIMEOUT.as_secs()
                ),
            ),
            ProcessError::Truncated { limit, .. } => AppError::coded(
                "GIT-029",
                ErrorClass::UserFixable,
                format!(
                    "git {:?} printed more than the {limit}-byte output limit for git; \
                     narrow the request (fewer files or a smaller range)",
                    args
                ),
            ),
            err => AppError::coded(
                "GIT-003",
                ErrorClass::Transient,
                format!("git {:?} wait failed: {err}", args),
            ),
        })
}

pub(crate) async fn run_git(cwd: &Path, args: &[&str]) -> AppResult<(i32, String, String)> {
    run_git_with_env(cwd, args, &[]).await
}

pub(crate) fn require_existing_dir(raw: &str, label: &str) -> AppResult<PathBuf> {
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

pub(crate) fn parse_porcelain_paths(stdout: &str) -> Vec<String> {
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
                "--no-optional-locks",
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
        let (det_code, det_out, _) =
            run_git(&active_dir, &["rev-parse", "--short", "HEAD"]).await?;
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
/// Delegates to the single unified `create_worktree_in` implementation (U11).
pub async fn create_worktree(root_path: &str, branch_name: &str) -> AppResult<(String, String)> {
    create_worktree_in(root_path, branch_name, None, None).await
}

/// The review panel anchors quoted lines to full Git object IDs and `a/`/`b/` paths, so the
/// patch format must not depend on user diff configuration.
async fn review_patch(dir: &Path, base: Option<&str>) -> AppResult<String> {
    let mut args = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--full-index",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    args.extend(base);
    args.extend(["--", ".", ":(exclude).worktrees"]);
    let (code, out, err) = run_git(dir, &args).await?;
    if code != 0 {
        return Err(AppError::coded(
            "GIT-007",
            ErrorClass::Transient,
            format!("git diff failed: {}", err.trim()),
        ));
    }
    Ok(out)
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
        review_patch(&dir, Some("HEAD")).await?
    } else {
        let staged = review_patch(&dir, Some("--cached")).await?;
        let unstaged = review_patch(&dir, None).await?;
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

pub(crate) fn is_safe_repo_relative_path(rel: &str) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
        assert_eq!(sanitize_worktree_dir_name("wt/t3c-p1-sec"), "wt-t3c-p1-sec");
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

    /// A real repository holding one blob of `size` zero bytes; returns the blob id.
    fn repo_with_blob(size: usize) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = resolve_git_binary();
        let init = std::process::Command::new(&git)
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .expect("git init");
        assert!(init.success());
        fs::write(dir.path().join("big.bin"), vec![0u8; size]).expect("write blob");
        let hashed = std::process::Command::new(&git)
            .args(["hash-object", "-w", "big.bin"])
            .current_dir(dir.path())
            .output()
            .expect("git hash-object");
        assert!(hashed.status.success());
        let oid = String::from_utf8(hashed.stdout)
            .expect("utf8")
            .trim()
            .to_owned();
        (dir, oid)
    }

    #[tokio::test]
    async fn git_output_above_the_process_default_cap_is_read_in_full() {
        let size = crate::process::DEFAULT_MAX_OUTPUT_BYTES + 1024 * 1024;
        let (dir, oid) = repo_with_blob(size);
        let out = run_git_output(dir.path(), None, &["cat-file", "blob", &oid], &[])
            .await
            .expect("a large blob fits the git output cap");
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), size);
    }

    #[tokio::test]
    async fn git_output_over_its_cap_fails_with_an_explicit_limit_error() {
        let (dir, oid) = repo_with_blob(4096);
        let err = run_git_capped(dir.path(), None, &["cat-file", "blob", &oid], &[], 1024)
            .await
            .expect_err("4096 bytes exceed a 1024-byte cap");
        assert_eq!(err.code(), "GIT-029", "{err}");
        let message = err.to_string();
        assert!(
            message.contains("1024-byte output limit"),
            "the message names the limit: {message}"
        );
        assert!(!message.contains("wait failed"), "{message}");
    }
}
