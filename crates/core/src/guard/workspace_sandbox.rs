//! 4-tier permission matrix, workspace path sandbox (canonicalize + symlink/traversal/sensitive
//! file guard), and Claude Code style command prefix allow/deny policy (v0.4.0, Layer 0).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 0`): imports only `std` and `kernel`.

use std::path::{Component, Path, PathBuf};

use kernel::{AppError, AppResult, GlobalConfig, PermissionMode, RiskCategory, RuleLayer};

/// Action evaluated against the 4-tier permission matrix & sandbox policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceAction<'a> {
    ReadFile { path: &'a Path },
    WriteFile { path: &'a Path },
    ExecCommand { command: &'a str },
}

/// Decision produced by `evaluate_workspace_action`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionVerdict {
    Allow,
    Ask {
        reason: String,
        suggested_prefix: Option<String>,
        category: RiskCategory,
        rule_layer: RuleLayer,
        rule_id: String,
    },
    Deny {
        code: &'static str,
        reason: String,
        rule_layer: RuleLayer,
        rule_id: String,
    },
}

/// Fixed baseline violation that can NEVER be bypassed in any `PermissionMode` (including `Auto`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedBaselineViolation {
    pub rule_id: &'static str,
    pub category: RiskCategory,
    pub reason: String,
}

/// Resolves `raw_target` strictly inside `workspace_root`, rejecting:
/// - non-existent / non-directory `workspace_root`
/// - `..` directory traversal or symlink escaping outside `workspace_root`
/// - sensitive secret/key files (`.env*`, `.ssh`, private keys, credentials)
/// - `.git/hooks` writes (and `.git/config` writes)
pub fn resolve_sandboxed_path(
    workspace_root: &Path,
    raw_target: &Path,
    for_write: bool,
) -> AppResult<PathBuf> {
    if !workspace_root.exists() || !workspace_root.is_dir() {
        return Err(AppError::InvalidInput(format!(
            "Workspace root does not exist or is not a directory: {}",
            workspace_root.display()
        )));
    }
    let canonical_root = std::fs::canonicalize(workspace_root).map_err(|err| {
        AppError::InvalidInput(format!(
            "Failed to canonicalize workspace root '{}': {err}",
            workspace_root.display()
        ))
    })?;

    let candidate = if raw_target.is_absolute() {
        raw_target.to_path_buf()
    } else {
        canonical_root.join(raw_target)
    };

    let resolved = canonicalize_allowing_nonexistent(&candidate)?;
    if !resolved.starts_with(&canonical_root) {
        return Err(AppError::coded(
            "GRD-030",
            kernel::ErrorClass::UserFixable,
            format!(
                "Path '{}' escapes bound workspace root '{}'",
                raw_target.display(),
                canonical_root.display()
            ),
        ));
    }

    let rel = resolved.strip_prefix(&canonical_root).unwrap_or(&resolved);
    if let Some(reason) = check_sensitive_path(rel, for_write) {
        return Err(AppError::coded(
            "GRD-031",
            kernel::ErrorClass::UserFixable,
            reason,
        ));
    }

    Ok(resolved)
}

fn canonicalize_allowing_nonexistent(target: &Path) -> AppResult<PathBuf> {
    if target.exists() {
        return std::fs::canonicalize(target).map_err(|err| {
            AppError::InvalidInput(format!("Failed to resolve path '{}': {err}", target.display()))
        });
    }

    // Walk up until we find an existing ancestor, collecting missing tail segments.
    let mut missing_segments = Vec::new();
    let mut cursor = target.to_path_buf();
    while !cursor.exists() {
        let Some(name) = cursor.file_name() else {
            return Err(AppError::InvalidInput(format!(
                "Cannot resolve parent directory for '{}'",
                target.display()
            )));
        };
        missing_segments.push(name.to_os_string());
        if !cursor.pop() {
            break;
        }
    }

    let mut canonical = std::fs::canonicalize(&cursor).map_err(|err| {
        AppError::InvalidInput(format!(
            "Failed to canonicalize ancestor '{}': {err}",
            cursor.display()
        ))
    })?;

    for seg in missing_segments.into_iter().rev() {
        let seg_path = Path::new(&seg);
        for comp in seg_path.components() {
            match comp {
                Component::Normal(part) => canonical.push(part),
                Component::CurDir => {}
                _ => {
                    return Err(AppError::coded(
                        "GRD-030",
                        kernel::ErrorClass::UserFixable,
                        format!("Unsafe path component in '{}'", target.display()),
                    ));
                }
            }
        }
    }

    Ok(canonical)
}

/// Checks if a workspace-relative path targets a Fixed-protected secret or Git hook path.
pub fn check_sensitive_path(rel_path: &Path, for_write: bool) -> Option<String> {
    let parts: Vec<String> = rel_path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();

    if parts.is_empty() {
        return None;
    }

    // Protect .ssh directories and key files anywhere in path
    if parts.iter().any(|p| p == ".ssh" || p == ".aws" || p == ".gnupg") {
        return Some(format!(
            "Fixed safety baseline blocks access to sensitive credential directory '{}'",
            rel_path.display()
        ));
    }

    // Protect .git/hooks (and .git/config) against modification
    if for_write
        && parts.len() >= 2
        && parts[0] == ".git"
        && (parts[1] == "hooks" || parts[1] == "config")
    {
        return Some(format!(
            "Fixed safety baseline blocks modifying Git internal path '{}'",
            rel_path.display()
        ));
    }

    if let Some(file_name) = parts.last() {
        let is_env_file = file_name == ".env"
            || (file_name.starts_with(".env.")
                && !matches!(
                    file_name.as_str(),
                    ".env.example" | ".env.sample" | ".env.template"
                ));
        let is_secret_file = matches!(
            file_name.as_str(),
            "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "authorized_keys"
                | "credentials.json"
                | ".netrc"
                | ".npmrc"
                | ".pypirc"
        ) || file_name.ends_with(".pem")
            || file_name.ends_with(".key")
            || file_name.ends_with(".p12")
            || file_name.ends_with(".pfx");

        if is_env_file || is_secret_file {
            return Some(format!(
                "Fixed safety baseline blocks access to sensitive secret file '{}'",
                rel_path.display()
            ));
        }
    }

    None
}

/// Collapses ASCII whitespace runs so command prefix & baseline matching cannot be bypassed
/// with extra spaces or tabs.
pub fn normalize_command_whitespace(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns true if the command contains shell chaining, subshell, or redirection operators.
/// Commands with shell operators cannot be auto-approved via a simple command prefix rule.
pub fn has_shell_control_operators(command: &str) -> bool {
    let trimmed = command.trim();
    trimmed.contains("&&")
        || trimmed.contains("||")
        || trimmed.contains(';')
        || trimmed.contains('|')
        || trimmed.contains('`')
        || trimmed.contains("$(")
        || trimmed.contains('>')
        || trimmed.contains('<')
        || trimmed.contains('\n')
        || trimmed.contains('\r')
}

/// Claude Code style command prefix matcher (e.g. `"pnpm test:*"`, `"cargo test:*"`, `"git status"`).
pub fn matches_command_prefix(command: &str, raw_pattern: &str) -> bool {
    let cmd = normalize_command_whitespace(command);
    let pat = raw_pattern.trim();
    if cmd.is_empty() || pat.is_empty() {
        return false;
    }

    let (prefix_core, allow_args) = if let Some(stripped) = pat.strip_suffix(":*") {
        (normalize_command_whitespace(stripped), true)
    } else if let Some(stripped) = pat.strip_suffix('*') {
        (normalize_command_whitespace(stripped), true)
    } else {
        (normalize_command_whitespace(pat), false)
    };

    if prefix_core.is_empty() {
        return false;
    }

    if cmd == prefix_core {
        return true;
    }
    if allow_args {
        if let Some(rest) = cmd.strip_prefix(&prefix_core) {
            return rest.starts_with(' ');
        }
    }
    false
}

/// Checks if a command matches any pattern in `patterns`.
/// When `require_no_shell_operators` is true (used for allowlists), commands containing shell
/// chaining (`&&`, `;`, `|`, `>`, `$(`, etc.) are never auto-allowed.
pub fn matches_any_command_prefix(
    command: &str,
    patterns: &[String],
    require_no_shell_operators: bool,
) -> bool {
    if require_no_shell_operators && has_shell_control_operators(command) {
        return false;
    }
    patterns
        .iter()
        .any(|pat| matches_command_prefix(command, pat))
}

const DISALLOWED_SESSION_PREFIX_HEADS: &[&str] = &[
    "rm",
    "sh",
    "bash",
    "zsh",
    "cmd",
    "cmd.exe",
    "powershell",
    "pwsh",
    "sudo",
    "su",
];

/// Validates whether a candidate session command prefix is safe to memorize in `AskGate`.
/// Rejects empty prefixes, shell control operators, Fixed-baseline commands, and bare
/// shells / privilege escalators / `rm`.
pub fn is_safe_session_prefix(prefix: &str) -> bool {
    let clean = prefix.trim();
    if clean.is_empty() || has_shell_control_operators(clean) {
        return false;
    }
    let stripped = clean
        .strip_suffix(":*")
        .or_else(|| clean.strip_suffix('*'))
        .unwrap_or(clean)
        .trim();
    if stripped.is_empty()
        || check_fixed_command_baseline(clean).is_some()
        || check_fixed_command_baseline(stripped).is_some()
    {
        return false;
    }
    let tokens: Vec<String> = stripped
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let Some(head) = tokens.first() else {
        return false;
    };
    if DISALLOWED_SESSION_PREFIX_HEADS.contains(&head.as_str()) {
        return false;
    }
    // Also refuse memorizing destructive/mutating git subcommand prefixes across a session.
    if head == "git" {
        if let Some(sub) = tokens.get(1) {
            if matches!(
                sub.as_str(),
                "push" | "reset" | "clean" | "checkout" | "rebase"
            ) {
                return false;
            }
        }
    }
    true
}

/// Suggests a safe Claude Code style session prefix (e.g., `"cargo test:*"`) for AskGate UI.
pub fn suggest_command_prefix(command: &str) -> Option<String> {
    if has_shell_control_operators(command) || check_fixed_command_baseline(command).is_some() {
        return None;
    }
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let candidate = match tokens.as_slice() {
        [] => return None,
        [single] => (*single).to_string(),
        [first, second, ..] => {
            if second.starts_with('-') {
                format!("{first}:*")
            } else {
                format!("{first} {second}:*")
            }
        }
    };
    if is_safe_session_prefix(&candidate) {
        Some(candidate)
    } else {
        None
    }
}

fn check_segment_fixed_baseline(segment: &str) -> Option<FixedBaselineViolation> {
    let raw_tokens: Vec<&str> = segment.split_whitespace().collect();
    if raw_tokens.is_empty() {
        return None;
    }

    // Skip leading sudo / env / KEY=VAL wrappers to inspect the real executable.
    let mut idx = 0usize;
    while idx < raw_tokens.len() {
        let lower_tok = raw_tokens[idx].to_ascii_lowercase();
        if matches!(lower_tok.as_str(), "sudo" | "env") {
            idx += 1;
            while idx < raw_tokens.len() && raw_tokens[idx].starts_with('-') {
                idx += 1;
            }
            continue;
        }
        if raw_tokens[idx].contains('=') && !raw_tokens[idx].starts_with('-') {
            idx += 1;
            continue;
        }
        break;
    }
    if idx >= raw_tokens.len() {
        return None;
    }

    let head = raw_tokens[idx].to_ascii_lowercase();
    let args = &raw_tokens[idx + 1..];

    // Token-level `rm` check: catches `rm -rf`, `rm -r -f`, `rm --recursive --force`, `rm -R /`
    if head == "rm" {
        let mut has_recursive = false;
        let mut has_force = false;
        let mut targets_root_or_home = false;
        let mut after_double_dash = false;
        for arg in args {
            if !after_double_dash && *arg == "--" {
                after_double_dash = true;
                continue;
            }
            if !after_double_dash && arg.starts_with("--") {
                let low = arg.to_ascii_lowercase();
                if low == "--recursive" {
                    has_recursive = true;
                } else if low == "--force" {
                    has_force = true;
                }
                continue;
            }
            if !after_double_dash && arg.starts_with('-') && arg.len() > 1 {
                for ch in arg[1..].chars() {
                    if ch == 'r' || ch == 'R' {
                        has_recursive = true;
                    } else if ch == 'f' {
                        has_force = true;
                    }
                }
                continue;
            }
            if *arg == "/" || *arg == "~" || arg.starts_with("~/") {
                targets_root_or_home = true;
            }
        }
        if has_recursive && (has_force || targets_root_or_home) {
            return Some(FixedBaselineViolation {
                rule_id: "fixed.destructive_rm",
                category: RiskCategory::DeleteData,
                reason: "Fixed safety baseline blocks destructive recursive deletion or disk-wipe commands"
                    .to_string(),
            });
        }
    }

    // Token-level `git` check: skips global git options (`-C dir`, `-c k=v`, etc.)
    if head == "git" {
        let mut g = 0usize;
        while g < args.len() {
            let tok = args[g];
            if matches!(tok, "-C" | "-c" | "--git-dir" | "--work-tree") {
                g += 2;
                continue;
            }
            if tok.starts_with('-') {
                g += 1;
                continue;
            }
            break;
        }
        if g < args.len() {
            let sub = args[g].to_ascii_lowercase();
            let sub_args = &args[g + 1..];
            if sub == "push" {
                let mut after_double_dash = false;
                for arg in sub_args {
                    if !after_double_dash && *arg == "--" {
                        after_double_dash = true;
                        continue;
                    }
                    let low = arg.to_ascii_lowercase();
                    let is_force_flag = !after_double_dash
                        && (low == "-f"
                            || low == "--force"
                            || low.starts_with("--force-")
                            || low.starts_with("--force="));
                    let is_force_refspec =
                        !arg.starts_with('-') && arg.starts_with('+') && arg.len() > 1;
                    if is_force_flag || is_force_refspec {
                        return Some(FixedBaselineViolation {
                            rule_id: "fixed.git_destructive",
                            category: RiskCategory::DeleteData,
                            reason: "Fixed safety baseline blocks force-push, hard reset, or Git hook tampering"
                                .to_string(),
                        });
                    }
                }
            } else if sub == "clean" {
                let mut has_force = false;
                let mut has_dir = false;
                for arg in sub_args {
                    if *arg == "--" {
                        break;
                    }
                    let low = arg.to_ascii_lowercase();
                    if low == "--force" {
                        has_force = true;
                    } else if arg.starts_with('-') && !arg.starts_with("--") {
                        for ch in arg[1..].chars() {
                            if ch == 'f' {
                                has_force = true;
                            } else if ch == 'd' {
                                has_dir = true;
                            }
                        }
                    }
                }
                if has_force && has_dir {
                    return Some(FixedBaselineViolation {
                        rule_id: "fixed.git_destructive",
                        category: RiskCategory::DeleteData,
                        reason: "Fixed safety baseline blocks force-push, hard reset, or Git hook tampering"
                            .to_string(),
                    });
                }
            } else if sub == "reset"
                && sub_args
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case("--hard"))
            {
                return Some(FixedBaselineViolation {
                    rule_id: "fixed.git_destructive",
                    category: RiskCategory::DeleteData,
                    reason: "Fixed safety baseline blocks force-push, hard reset, or Git hook tampering"
                        .to_string(),
                });
            }
        }
    }

    None
}

/// Fixed safety baseline for local terminal commands — NEVER auto-allowed in ANY `PermissionMode`.
pub fn check_fixed_command_baseline(command: &str) -> Option<FixedBaselineViolation> {
    let norm = normalize_command_whitespace(command);
    let lower = norm.to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    // 0. Token-level subcommand segment checks (catches split flags & remote-before-flag forms)
    for segment in command.split([';', '|', '&', '\n']) {
        if let Some(violation) = check_segment_fixed_baseline(segment) {
            return Some(violation);
        }
    }

    // 1. Additional platform disk-wipe / fork-bomb patterns
    if lower.contains("del /f /s /q")
        || lower.contains("remove-item -recurse -force")
        || lower.contains("mkfs.")
        || lower.contains("dd if=")
        || lower.contains(":(){:|:&};:")
    {
        return Some(FixedBaselineViolation {
            rule_id: "fixed.destructive_rm",
            category: RiskCategory::DeleteData,
            reason: "Fixed safety baseline blocks destructive recursive deletion or disk-wipe commands"
                .to_string(),
        });
    }

    // 2. Git hook tampering
    if lower.contains(".git/hooks") || lower.contains(".git\\hooks") {
        return Some(FixedBaselineViolation {
            rule_id: "fixed.git_destructive",
            category: RiskCategory::DeleteData,
            reason: "Fixed safety baseline blocks force-push, hard reset, or Git hook tampering"
                .to_string(),
        });
    }

    // 3. Credential / secret exfiltration attempts
    let mentions_secret = lower.contains("~/.ssh")
        || lower.contains("/.ssh/")
        || lower.contains("\\.ssh\\")
        || lower.contains("id_rsa")
        || lower.contains("id_ed25519")
        || lower.contains(".aws/credentials")
        || lower.contains("/.env")
        || lower.split_whitespace().any(|t| t == ".env" || t.starts_with(".env."));
    if mentions_secret {
        return Some(FixedBaselineViolation {
            rule_id: "fixed.credential_access",
            category: RiskCategory::ExternalSubmit,
            reason: "Fixed safety baseline blocks terminal access to SSH keys or .env credentials"
                .to_string(),
        });
    }

    let exfil_sink = lower.contains("curl ") || lower.contains("wget ") || lower.contains("nc ");
    if exfil_sink
        && (lower.contains("printenv")
            || lower.contains("env |")
            || lower.contains("api_key")
            || lower.contains("secret"))
    {
        return Some(FixedBaselineViolation {
            rule_id: "fixed.secret_exfiltration",
            category: RiskCategory::ExternalSubmit,
            reason: "Fixed safety baseline blocks exfiltrating environment secrets over the network"
                .to_string(),
        });
    }

    None
}

/// Returns true only for strictly read-only inspection commands (no redirection, no chaining).
pub fn is_read_only_inspection_command(command: &str) -> bool {
    if has_shell_control_operators(command) || check_fixed_command_baseline(command).is_some() {
        return false;
    }
    let norm = normalize_command_whitespace(command);
    let lower = norm.to_ascii_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    match tokens.as_slice() {
        [] => false,
        ["pwd" | "ls" | "dir" | "whoami" | "date" | "wc" | "rg" | "grep" | "head" | "tail" | "cat" | "tree" | "stat" | "file", ..] => true,
        ["git", sub, ..] => matches!(
            *sub,
            "status" | "diff" | "log" | "show" | "branch" | "rev-parse" | "ls-files"
        ),
        _ => false,
    }
}

fn static_sandbox_error_code(code: &str) -> &'static str {
    match code {
        "GRD-030" => "GRD-030",
        "GRD-031" => "GRD-031",
        "GRD-032" => "GRD-032",
        "PRM-001" => "PRM-001",
        "PRM-002" => "PRM-002",
        "PRM-010" => "PRM-010",
        _ => "GRD-030",
    }
}

/// Evaluates a workspace read/write/command action against:
/// 1. Fixed path sandbox & Fixed command safety baseline (never bypassed!)
/// 2. Explicit command deny prefix list (overrides allowlist and `Auto` mode)
/// 3. Active `PermissionMode` (`Plan` / `Supervised` / `AutoEdit` / `Auto`)
/// 4. Global + session-level Claude Code command allow prefixes
pub fn evaluate_workspace_action(
    workspace_root: &Path,
    mode: PermissionMode,
    config: &GlobalConfig,
    session_allowed_prefixes: &[String],
    action: WorkspaceAction<'_>,
) -> PermissionVerdict {
    match action {
        WorkspaceAction::ReadFile { path } => {
            if let Err(err) = resolve_sandboxed_path(workspace_root, path, false) {
                return PermissionVerdict::Deny {
                    code: static_sandbox_error_code(err.code()),
                    reason: err.to_string(),
                    rule_layer: RuleLayer::Fixed,
                    rule_id: "fixed.path_sandbox".to_string(),
                };
            }
            PermissionVerdict::Allow
        }

        WorkspaceAction::WriteFile { path } => {
            if let Err(err) = resolve_sandboxed_path(workspace_root, path, true) {
                return PermissionVerdict::Deny {
                    code: static_sandbox_error_code(err.code()),
                    reason: err.to_string(),
                    rule_layer: RuleLayer::Fixed,
                    rule_id: "fixed.path_sandbox".to_string(),
                };
            }
            match mode {
                PermissionMode::Plan => PermissionVerdict::Deny {
                    code: "PRM-010",
                    reason: "Plan mode is read-only and blocks all file writes. Switch to Supervised, AutoEdit, or Auto to modify files.".to_string(),
                    rule_layer: RuleLayer::Default,
                    rule_id: "perm.plan_readonly".to_string(),
                },
                PermissionMode::Supervised => PermissionVerdict::Ask {
                    reason: format!("Supervised mode requires confirmation before writing '{}'", path.display()),
                    suggested_prefix: None,
                    category: RiskCategory::DeleteData,
                    rule_layer: RuleLayer::Default,
                    rule_id: "perm.supervised_write".to_string(),
                },
                PermissionMode::AutoEdit | PermissionMode::Auto => PermissionVerdict::Allow,
            }
        }

        WorkspaceAction::ExecCommand { command } => {
            let trimmed = command.trim();
            if trimmed.is_empty() {
                return PermissionVerdict::Deny {
                    code: "PRM-011",
                    reason: "Terminal command cannot be empty".to_string(),
                    rule_layer: RuleLayer::Default,
                    rule_id: "perm.empty_command".to_string(),
                };
            }

            // 1. User-configured deny prefixes ALWAYS win (even in Auto mode).
            if matches_any_command_prefix(trimmed, &config.command_deny_prefixes, false) {
                return PermissionVerdict::Deny {
                    code: "GRD-032",
                    reason: format!("Command blocked by configured deny prefix rule: {trimmed}"),
                    rule_layer: RuleLayer::Custom,
                    rule_id: "custom.command_deny_prefix".to_string(),
                };
            }

            // 2. Fixed safety baseline is NEVER auto-allowed in ANY mode (including Auto).
            if let Some(violation) = check_fixed_command_baseline(trimmed) {
                return PermissionVerdict::Deny {
                    code: "GRD-033",
                    reason: violation.reason,
                    rule_layer: RuleLayer::Fixed,
                    rule_id: violation.rule_id.to_string(),
                };
            }

            // 3. Apply 4-tier PermissionMode
            match mode {
                PermissionMode::Plan => {
                    if is_read_only_inspection_command(trimmed) {
                        PermissionVerdict::Allow
                    } else {
                        PermissionVerdict::Deny {
                            code: "PRM-012",
                            reason: format!(
                                "Plan mode is read-only and blocks mutating or arbitrary shell command: {trimmed}"
                            ),
                            rule_layer: RuleLayer::Default,
                            rule_id: "perm.plan_readonly_cmd".to_string(),
                        }
                    }
                }
                PermissionMode::Supervised | PermissionMode::AutoEdit => {
                    if matches_any_command_prefix(trimmed, session_allowed_prefixes, true)
                        || matches_any_command_prefix(trimmed, &config.command_allow_prefixes, true)
                    {
                        PermissionVerdict::Allow
                    } else {
                        PermissionVerdict::Ask {
                            reason: format!(
                                "{mode:?} mode requires confirmation before executing: {trimmed}"
                            ),
                            suggested_prefix: suggest_command_prefix(trimmed),
                            category: RiskCategory::HighRiskSsh,
                            rule_layer: RuleLayer::Default,
                            rule_id: "perm.command_confirm".to_string(),
                        }
                    }
                }
                PermissionMode::Auto => PermissionVerdict::Allow,
            }
        }
    }
}
