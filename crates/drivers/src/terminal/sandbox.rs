//! R1 OS-level terminal sandbox (`crates/drivers/src/terminal/sandbox.rs`).
//!
//! Single terminal process spawning entrypoint (`spawn_sandboxed`) enforced by `pnpm check`.
//! - macOS: runs every terminal command under `/usr/bin/sandbox-exec -p <profile>` (overridable
//!   via `NOEXP_SANDBOX_EXEC_BIN`), blocking writes outside the bound workspace/worktree +
//!   per-run temporary directory (or full read-only in Plan mode), and blocking reads of
//!   `~/.ssh`, Keychains, `noexp` data directories, and sibling worktrees.
//! - Non-macOS or unavailable `sandbox-exec`: never silently executes unsandboxed; returns
//!   `TRM-020` unless the caller explicitly passes `allow_unsandboxed_once = true` after
//!   obtaining per-command user approval through `AskGate`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::{Child, Command};
use uuid::Uuid;

use kernel::{AppError, AppResult, ErrorClass, SandboxAvailability, TerminalSandboxPolicy};

/// Optional override path for the macOS `sandbox-exec` binary (default: `/usr/bin/sandbox-exec`).
pub const ENV_SANDBOX_EXEC_BIN: &str = "NOEXP_SANDBOX_EXEC_BIN";
#[cfg(target_os = "macos")]
const DEFAULT_MACOS_SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// RAII guard owning the per-command temporary directory so it is always cleaned up on drop.
pub struct RunTempDirGuard {
    path: PathBuf,
}

impl RunTempDirGuard {
    fn create() -> AppResult<Self> {
        let dir = std::env::temp_dir().join(format!("noexp-run-tmp-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).map_err(|err| {
            AppError::coded(
                "TRM-022",
                ErrorClass::Transient,
                format!(
                    "Failed to create sandboxed command temp dir '{}': {err}",
                    dir.display()
                ),
            )
        })?;
        Ok(Self { path: dir })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RunTempDirGuard {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    module = "TRM",
                    code = "TRM-022",
                    path = %self.path.display(),
                    error = %err,
                    "Failed to clean up sandboxed command temp dir"
                );
            }
        }
    }
}

/// Handle returned by `spawn_sandboxed` pairing the child process with its RAII temp-dir guard.
pub struct SandboxedSpawn {
    pub child: Child,
    pub sandboxed: bool,
    _temp_dir_guard: Option<RunTempDirGuard>,
}

/// Probes whether OS-level sandboxing is available on this host.
pub fn probe_sandbox_availability() -> SandboxAvailability {
    match resolve_sandbox_exec_binary() {
        Ok(_) => SandboxAvailability::Available,
        Err(reason) => SandboxAvailability::Unavailable { reason },
    }
}

fn resolve_sandbox_exec_binary() -> Result<PathBuf, String> {
    #[cfg(target_os = "macos")]
    {
        crate::binary_lookup::resolve_binary(&crate::binary_lookup::BinarySpec {
            tool: "sandbox-exec",
            explicit: None,
            env_var: ENV_SANDBOX_EXEC_BIN,
            discovery_disabled: false,
            test_mode_block_code: None,
            invalid_code: "TRM-024",
            not_found_code: "TRM-025",
            not_found_hint: &format!("checked {DEFAULT_MACOS_SANDBOX_EXEC}"),
            candidates: vec![PathBuf::from(DEFAULT_MACOS_SANDBOX_EXEC)],
        })
        .map_err(|err| format!("[{}] {}", err.code(), err.detail()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(format!(
            "OS sandbox is only supported on macOS (current platform: {})",
            std::env::consts::OS
        ))
    }
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(canon) => canon,
        Err(_) => path.to_path_buf(),
    }
}

fn escape_sbpl_path(path: &Path) -> AppResult<String> {
    let raw = path.to_string_lossy();
    if raw.contains('\0') || raw.chars().any(|c| c.is_control()) {
        return Err(AppError::coded(
            "TRM-023",
            ErrorClass::UserFixable,
            "Sandbox path contains forbidden control characters",
        ));
    }
    let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(escaped)
}

fn collect_denied_read_dirs(
    workspace_canon: Option<&Path>,
    policy: &TerminalSandboxPolicy,
    default_data_dir: Option<&Path>,
    home: &Path,
) -> Vec<PathBuf> {
    let home = canonicalize_best_effort(home);
    let app_support = home.join("Library").join("Application Support");
    let mut denied = vec![home.join(".ssh"), home.join("Library").join("Keychains")];
    // Every build's data directory: gray and official builds keep separate data on one machine
    // (ADR-016), and neither build's agent may read the other's database or palace keys.
    denied.extend(
        kernel::BUILD_APP_IDENTIFIERS
            .iter()
            .map(|id| app_support.join(id)),
    );
    denied.push(PathBuf::from("/Library/Keychains"));

    if let Some(ref data_dir) = policy.data_dir {
        denied.push(canonicalize_best_effort(data_dir));
    }
    if let Some(default_dir) = default_data_dir {
        denied.push(canonicalize_best_effort(default_dir));
    }

    // Block sibling conversation worktrees under `<repo>/.worktrees`.
    if let Some(ws) = workspace_canon {
        let nested_worktrees = ws.join(".worktrees");
        if nested_worktrees.is_dir() {
            denied.push(canonicalize_best_effort(&nested_worktrees));
        }
        if let Some(parent) = ws.parent() {
            if parent.file_name().and_then(|n| n.to_str()) == Some(".worktrees") {
                denied.push(canonicalize_best_effort(parent));
            }
        }
    }

    denied.sort();
    denied.dedup();
    denied
}

fn collect_ancestor_metadata_dirs(allowed_subpath: &Path, denied_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut ancestors = Vec::new();
    for denied in denied_dirs {
        if allowed_subpath.starts_with(denied) && allowed_subpath != denied {
            let mut cursor = allowed_subpath.parent();
            while let Some(dir) = cursor {
                ancestors.push(dir.to_path_buf());
                if dir == denied {
                    break;
                }
                cursor = dir.parent();
            }
        }
    }
    ancestors.sort();
    ancestors.dedup();
    ancestors
}

/// Builds the macOS SBPL (`sandbox-exec -p`) profile strictly from `TerminalSandboxPolicy` (M18 R1).
pub fn build_macos_sandbox_profile(
    policy: &TerminalSandboxPolicy,
    run_temp_dir: Option<&Path>,
    default_data_dir: Option<&Path>,
) -> AppResult<String> {
    let workspace_canon = policy
        .workspace_root
        .as_deref()
        .map(canonicalize_best_effort);
    let temp_canon = run_temp_dir.map(canonicalize_best_effort);
    let home = kernel::home_dir().ok_or_else(|| {
        AppError::coded(
            "TRM-026",
            ErrorClass::UserFixable,
            "Neither HOME nor USERPROFILE names a directory, so the sandbox cannot protect ~/.ssh, Keychains or the app data directory",
        )
    })?;
    let denied_dirs =
        collect_denied_read_dirs(workspace_canon.as_deref(), policy, default_data_dir, &home);

    let mut lines = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        "(deny file-write*)".to_string(),
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\"))".to_string(),
    ];

    // Deny reading & writing sensitive host paths and app data directories FIRST.
    for dir in &denied_dirs {
        let escaped = escape_sbpl_path(dir)?;
        lines.push(format!("(deny file-read* (subpath \"{escaped}\"))"));
        lines.push(format!("(deny file-write* (subpath \"{escaped}\"))"));
    }

    // Re-allow ancestor metadata + own workspace/worktree AFTER data-dir deny rules (U11: later rules win).
    if let Some(ref ws) = workspace_canon {
        for ancestor in collect_ancestor_metadata_dirs(ws, &denied_dirs) {
            let escaped = escape_sbpl_path(&ancestor)?;
            lines.push(format!(
                "(allow file-read-metadata (literal \"{escaped}\"))"
            ));
        }
        let ws_escaped = escape_sbpl_path(ws)?;
        lines.push(format!("(allow file-read* (subpath \"{ws_escaped}\"))"));
        if !policy.read_only {
            lines.push(format!("(allow file-write* (subpath \"{ws_escaped}\"))"));
        }
    }

    if let Some(ref tmp) = temp_canon {
        for ancestor in collect_ancestor_metadata_dirs(tmp, &denied_dirs) {
            let escaped = escape_sbpl_path(&ancestor)?;
            lines.push(format!(
                "(allow file-read-metadata (literal \"{escaped}\"))"
            ));
        }
        let tmp_escaped = escape_sbpl_path(tmp)?;
        lines.push(format!("(allow file-read* (subpath \"{tmp_escaped}\"))"));
        if !policy.read_only {
            lines.push(format!("(allow file-write* (subpath \"{tmp_escaped}\"))"));
        }
    }

    if !policy.allow_network {
        lines.push("(deny network*)".to_string());
    }

    Ok(lines.join("\n"))
}

/// Single terminal child-process spawn site inside `crates/drivers/src/terminal/`.
fn spawn_child_process(
    program: &Path,
    args: &[String],
    cwd: &Path,
    temp_dir: Option<&Path>,
    hook_active: bool,
) -> AppResult<Child> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(tmp) = temp_dir {
        cmd.env("TMPDIR", tmp);
    }
    if hook_active {
        cmd.env("NOEXP_HOOK_ACTIVE", "1");
    }

    #[cfg(unix)]
    {
        // Isolate child shell and any spawned subprocesses into their own process group
        // so forced cancellation terminates the entire tree immediately.
        cmd.process_group(0);
    }

    cmd.spawn().map_err(|err| {
        AppError::coded(
            "TRM-001",
            ErrorClass::UserFixable,
            format!(
                "Failed to launch terminal process '{}': {err}",
                program.display()
            ),
        )
    })
}

/// THE single terminal command spawn entrypoint for the entire application (R1).
///
/// Enforces OS sandboxing on macOS via `sandbox-exec` and refuses unsandboxed execution
/// when the sandbox is unavailable unless `policy.allow_unsandboxed_once` was explicitly
/// set after per-command user approval through `AskGate`.
pub fn spawn_sandboxed(
    shell_bin: &str,
    shell_args: &[String],
    cwd: &Path,
    policy: &TerminalSandboxPolicy,
    default_data_dir: Option<&Path>,
) -> AppResult<SandboxedSpawn> {
    match resolve_sandbox_exec_binary() {
        Ok(sandbox_bin) if !policy.allow_unsandboxed_once => {
            let temp_guard = if policy.read_only {
                None
            } else {
                Some(RunTempDirGuard::create()?)
            };
            let temp_path = temp_guard.as_ref().map(RunTempDirGuard::path);
            let profile = build_macos_sandbox_profile(policy, temp_path, default_data_dir)?;
            let mut full_args = Vec::with_capacity(shell_args.len() + 3);
            full_args.push("-p".to_string());
            full_args.push(profile);
            full_args.push(shell_bin.to_string());
            full_args.extend(shell_args.iter().cloned());
            let child =
                spawn_child_process(&sandbox_bin, &full_args, cwd, temp_path, policy.hook_active)?;
            Ok(SandboxedSpawn {
                child,
                sandboxed: true,
                _temp_dir_guard: temp_guard,
            })
        }
        Ok(_) => {
            tracing::warn!(
                module = "TRM",
                code = "TRM-021",
                cwd = %cwd.display(),
                "Executing single user-approved command outside OS sandbox"
            );
            let child = spawn_child_process(
                Path::new(shell_bin),
                shell_args,
                cwd,
                None,
                policy.hook_active,
            )?;
            Ok(SandboxedSpawn {
                child,
                sandboxed: false,
                _temp_dir_guard: None,
            })
        }
        Err(reason) => {
            if !policy.allow_unsandboxed_once {
                tracing::warn!(
                    module = "TRM",
                    code = "TRM-020",
                    reason = %reason,
                    "OS sandbox unavailable; refused unsandboxed terminal spawn without explicit user approval"
                );
                return Err(AppError::coded(
                    "TRM-020",
                    ErrorClass::UserFixable,
                    format!(
                        "OS sandbox unavailable: {reason}. Every command requires explicit confirmation."
                    ),
                ));
            }
            tracing::warn!(
                module = "TRM",
                code = "TRM-020",
                reason = %reason,
                cwd = %cwd.display(),
                "OS sandbox unavailable; executing single user-approved command unsandboxed"
            );
            let child = spawn_child_process(
                Path::new(shell_bin),
                shell_args,
                cwd,
                None,
                policy.hook_active,
            )?;
            Ok(SandboxedSpawn {
                child,
                sandboxed: false,
                _temp_dir_guard: None,
            })
        }
    }
}

/// Returns true when stderr indicates the OS sandbox denied an out-of-bounds file/network op.
pub fn looks_like_sandbox_denial(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("operation not permitted")
        || lower.contains("permission denied")
        || lower.contains("sandbox")
}

/// Appends the M18 R1 boundary annotation while preserving the raw OS error verbatim.
pub fn annotate_sandbox_boundary_stderr(stderr: String) -> String {
    if stderr.contains("这是沙箱边界") {
        return stderr;
    }
    let suffix = "[sandbox] This is a sandbox boundary (这是沙箱边界).";
    if stderr.trim().is_empty() {
        suffix.to_string()
    } else if stderr.ends_with('\n') {
        format!("{stderr}{suffix}\n")
    } else {
        format!("{stderr}\n{suffix}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denied_read_dirs_cover_the_given_home() {
        let home = tempfile::tempdir().expect("home");
        let canon_home = fs::canonicalize(home.path()).expect("canon");
        let policy = TerminalSandboxPolicy::for_workspace(None, None, false);
        let denied = collect_denied_read_dirs(None, &policy, None, home.path());
        let app_support = canon_home.join("Library").join("Application Support");
        assert!(denied.contains(&canon_home.join(".ssh")));
        assert!(denied.contains(&canon_home.join("Library").join("Keychains")));
        // Gray and official builds keep separate data directories on one machine (ADR-016); each
        // build's sandbox hides both, so neither build's agent can read the other's database or keys.
        assert!(denied.contains(&app_support.join("ai.noexp.workspace")));
        assert!(denied.contains(&app_support.join("ai.noexp.workspace.gray")));
    }
}
