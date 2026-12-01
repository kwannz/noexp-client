//! 4-tier permission matrix, workspace path sandbox (step-by-step symlink_metadata + traversal
//! + sensitive file guard), and Claude Code style command prefix allow/deny policy (Layer 0).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 0`): imports only `std` and `kernel`.

use std::path::{Component, Path, PathBuf};

use kernel::{AppError, AppResult, ErrorClass, GlobalConfig, PermissionMode, RiskCategory, RuleLayer};

const MAX_SYMLINK_DEPTH: usize = 16;
const MAX_SUBSHELL_DEPTH: usize = 6;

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

fn fixed_violation(
    rule_id: &'static str,
    category: RiskCategory,
    reason: &str,
) -> FixedBaselineViolation {
    FixedBaselineViolation {
        rule_id,
        category,
        reason: reason.to_string(),
    }
}

fn deny_verdict(
    code: &'static str,
    reason: impl Into<String>,
    rule_layer: RuleLayer,
    rule_id: impl Into<String>,
) -> PermissionVerdict {
    PermissionVerdict::Deny {
        code,
        reason: reason.into(),
        rule_layer,
        rule_id: rule_id.into(),
    }
}

/// Validates terminal `cwd` against the conversation's bound workspace.
/// When no workspace is bound, rejects arbitrary user/model-supplied `req.cwd` (`GRD-034`).
pub fn resolve_terminal_cwd(
    bound_workspace: Option<&Path>,
    requested_cwd: Option<&str>,
) -> AppResult<Option<PathBuf>> {
    let clean_req = requested_cwd.map(str::trim).filter(|s| !s.is_empty());
    match (bound_workspace, clean_req) {
        (None, Some(raw)) => Err(AppError::coded(
            "GRD-034",
            ErrorClass::UserFixable,
            format!("Arbitrary terminal cwd '{raw}' is rejected when no project workspace is bound"),
        )),
        (None, None) => Ok(None),
        (Some(root), None) => Ok(Some(root.to_path_buf())),
        (Some(root), Some(raw)) => Ok(Some(resolve_sandboxed_path(root, Path::new(raw), false)?)),
    }
}

/// Resolves `raw_target` strictly inside `workspace_root`, rejecting:
/// - non-existent / non-directory `workspace_root`
/// - `..` traversal, existing symlinks, OR dangling/intermediate symlinks escaping root
/// - sensitive secret/key files (`.env*`, `.ssh`, `.git/config`, `.git/hooks`, keys, credentials)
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

    let resolved = resolve_path_step_by_step(&candidate, 0)?;
    if !resolved.starts_with(&canonical_root) {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            format!(
                "Path '{}' escapes bound workspace root '{}'",
                raw_target.display(),
                canonical_root.display()
            ),
        ));
    }

    let rel = resolved.strip_prefix(&canonical_root).unwrap_or(&resolved);
    if let Some(reason) = check_sensitive_path(rel, for_write) {
        return Err(AppError::coded("GRD-031", ErrorClass::UserFixable, reason));
    }

    Ok(resolved)
}

/// Step-by-step `symlink_metadata()` resolver following existing, intermediate, and dangling
/// symlinks without relying on `Path::exists()`, catching dangling-symlink escapes while
/// preserving macOS `/var -> /private/var` compatibility.
fn resolve_path_step_by_step(path: &Path, depth: usize) -> AppResult<PathBuf> {
    if depth > MAX_SYMLINK_DEPTH {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            format!("Symlink resolution exceeded depth limit for '{}'", path.display()),
        ));
    }

    let mut current = PathBuf::new();
    let components: Vec<Component<'_>> = path.components().collect();
    for (idx, comp) in components.iter().enumerate() {
        match comp {
            Component::Prefix(p) => current.push(p.as_os_str()),
            Component::RootDir => current.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                current.pop();
            }
            Component::Normal(part) => {
                current.push(part);
                if let Ok(meta) = std::fs::symlink_metadata(&current) {
                    if meta.file_type().is_symlink() {
                        let link_target = std::fs::read_link(&current).map_err(|err| {
                            AppError::coded(
                                "GRD-030",
                                ErrorClass::UserFixable,
                                format!("Failed to read symlink '{}': {err}", current.display()),
                            )
                        })?;
                        let mut rebased = if link_target.is_absolute() {
                            link_target
                        } else {
                            let mut parent = current.clone();
                            parent.pop();
                            parent.join(link_target)
                        };
                        for remaining in &components[idx + 1..] {
                            rebased.push(remaining.as_os_str());
                        }
                        return resolve_path_step_by_step(&rebased, depth + 1);
                    }
                }
            }
        }
    }
    Ok(current)
}

/// Checks if a workspace-relative path targets a Fixed-protected secret or Git internal path.
pub fn check_sensitive_path(rel_path: &Path, _for_write: bool) -> Option<String> {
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

    if parts.iter().any(|p| p == ".ssh" || p == ".aws" || p == ".gnupg") {
        return Some(format!(
            "Fixed safety baseline blocks access to sensitive credential directory '{}'",
            rel_path.display()
        ));
    }

    // Protect `.git/config`, `.git/credentials`, and `.git/hooks` against BOTH read and write.
    if parts.len() >= 2
        && parts[0] == ".git"
        && matches!(parts[1].as_str(), "config" | "credentials" | "hooks")
    {
        return Some(format!(
            "Fixed safety baseline blocks access to sensitive Git internal path '{}'",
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
                | ".git-credentials"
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

pub fn normalize_command_whitespace(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns true if the command contains ANY shell chaining, backgrounding (`&`), subshell,
/// or redirection operators. Commands with shell operators cannot be auto-approved via allowlist.
pub fn has_shell_control_operators(command: &str) -> bool {
    let t = command.trim();
    t.contains('&')
        || t.contains(';')
        || t.contains('|')
        || t.contains('`')
        || t.contains("$(")
        || t.contains('>')
        || t.contains('<')
        || t.contains('\n')
        || t.contains('\r')
}

fn unquote_shell_token(tok: &str) -> String {
    let trimmed = tok.trim();
    let stripped = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    stripped.trim_start_matches('\\').to_string()
}

fn normalize_exec_head(raw_token: &str) -> String {
    let unquoted = unquote_shell_token(raw_token);
    let base = unquoted
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&unquoted)
        .to_ascii_lowercase();
    base.strip_suffix(".exe").unwrap_or(&base).to_string()
}

fn tokenize_shell_segment(segment: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let (mut in_single, mut in_double) = (false, false);
    let mut chars = segment.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                if let Some(next_ch) = chars.next() {
                    current.push(next_ch);
                }
            }
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Recursively splits a command across ALL shell separators (`;`, `&&`, `||`, `|`, `&`, `\n`, `\r`),
/// extracts embedded `$(...)` and backtick `` `...` `` subshells, and unwraps `sh -c`/`bash -c`
/// /`zsh -c`/`cmd /c`/`pwsh -c` nested command strings.
pub fn extract_effective_command_segments(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    collect_command_segments_recursive(command, 0, &mut out);
    out
}

fn collect_command_segments_recursive(cmd: &str, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_SUBSHELL_DEPTH || cmd.trim().is_empty() {
        return;
    }

    let mut rest = cmd;
    while let Some((_, after)) = rest.split_once('`') {
        if let Some((inner, tail)) = after.split_once('`') {
            collect_command_segments_recursive(inner, depth + 1, out);
            rest = tail;
        } else {
            break;
        }
    }

    let bytes = cmd.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'$' && bytes[i + 1] == b'(' {
            let start = i + 2;
            let (mut paren_depth, mut j) = (1usize, start);
            while j < bytes.len() && paren_depth > 0 {
                if bytes[j] == b'(' {
                    paren_depth += 1;
                } else if bytes[j] == b')' {
                    paren_depth -= 1;
                }
                j += 1;
            }
            if paren_depth == 0 && j > start {
                collect_command_segments_recursive(&cmd[start..j - 1], depth + 1, out);
                i = j;
                continue;
            }
        }
        i += 1;
    }

    let (mut seg_start, mut k) = (0usize, 0usize);
    let (mut in_single, mut in_double) = (false, false);
    let mut raw_segments: Vec<&str> = Vec::new();
    while k < bytes.len() {
        let b = bytes[k];
        if b == b'\'' && !in_double {
            in_single = !in_single;
            k += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            k += 1;
            continue;
        }
        if !in_single && !in_double && matches!(b, b';' | b'|' | b'&' | b'\n' | b'\r') {
            raw_segments.push(&cmd[seg_start..k]);
            k += 1;
            seg_start = k;
            continue;
        }
        k += 1;
    }
    if seg_start <= cmd.len() {
        raw_segments.push(&cmd[seg_start..]);
    }

    for seg in raw_segments {
        let trimmed = seg.trim();
        if trimmed.is_empty() {
            continue;
        }
        out.push(trimmed.to_string());
        let tokens = tokenize_shell_segment(trimmed);
        if let Some(inner_script) = unwrap_shell_c_payload(&tokens) {
            collect_command_segments_recursive(&inner_script, depth + 1, out);
        }
    }
}

fn strip_command_wrappers(tokens: &[String]) -> Option<(String, &[String])> {
    let mut idx = 0usize;
    while idx < tokens.len() {
        let head = normalize_exec_head(&tokens[idx]);
        if matches!(
            head.as_str(),
            "sudo" | "env" | "command" | "builtin" | "exec" | "nohup" | "time" | "nice"
        ) {
            idx += 1;
            while idx < tokens.len() && tokens[idx].starts_with('-') {
                let flag = tokens[idx].as_str();
                idx += 1;
                if matches!(flag, "-u" | "-g" | "-C" | "-n") && idx < tokens.len() {
                    idx += 1;
                }
            }
            continue;
        }
        if tokens[idx].contains('=') && !tokens[idx].starts_with('-') {
            idx += 1;
            continue;
        }
        break;
    }
    if idx >= tokens.len() {
        return None;
    }
    Some((normalize_exec_head(&tokens[idx]), &tokens[idx + 1..]))
}

fn unwrap_shell_c_payload(tokens: &[String]) -> Option<String> {
    let (head, args) = strip_command_wrappers(tokens)?;
    if matches!(head.as_str(), "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish") {
        for (i, arg) in args.iter().enumerate() {
            let low = arg.to_ascii_lowercase();
            let is_c = low == "-c"
                || (low.starts_with('-') && !low.starts_with("--") && low.contains('c'));
            if is_c {
                if let Some(script) = args.get(i + 1) {
                    return Some(script.clone());
                }
            }
        }
    } else if matches!(head.as_str(), "cmd" | "pwsh" | "powershell") {
        for (i, arg) in args.iter().enumerate() {
            if matches!(arg.to_ascii_lowercase().as_str(), "/c" | "-c" | "-command") {
                if let Some(script) = args.get(i + 1) {
                    return Some(script.clone());
                }
            }
        }
    }
    None
}

fn normalize_segment_for_prefix_match(segment: &str) -> String {
    let tokens = tokenize_shell_segment(segment);
    let Some((head, args)) = strip_command_wrappers(&tokens) else {
        return normalize_command_whitespace(segment);
    };
    let mut parts = Vec::with_capacity(1 + args.len());
    parts.push(head);
    parts.extend(args.iter().cloned());
    parts.join(" ")
}

/// Claude Code style command prefix matcher (e.g. `"pnpm test:*"`, `"cargo test:*"`, `"git status"`).
pub fn matches_command_prefix(command: &str, raw_pattern: &str) -> bool {
    let cmd = normalize_command_whitespace(command);
    let pat = raw_pattern.trim();
    if cmd.is_empty() || pat.is_empty() {
        return false;
    }
    let (prefix_core, allow_args) = if let Some(s) = pat.strip_suffix(":*") {
        (normalize_command_whitespace(s), true)
    } else if let Some(s) = pat.strip_suffix('*') {
        (normalize_command_whitespace(s), true)
    } else {
        (normalize_command_whitespace(pat), false)
    };
    if prefix_core.is_empty() {
        return false;
    }
    if cmd == prefix_core {
        return true;
    }
    allow_args && cmd.strip_prefix(&prefix_core).is_some_and(|r| r.starts_with(' '))
}

/// Checks if a command matches any pattern in `patterns`.
/// - `require_no_shell_operators == true` (allowlists): rejects any shell operator outright.
/// - `require_no_shell_operators == false` (denylists): checks full command AND every recursively
///   extracted/unwrapped sub-command segment so chaining/subshells/`sh -c`/path prefixes cannot evade.
pub fn matches_any_command_prefix(
    command: &str,
    patterns: &[String],
    require_no_shell_operators: bool,
) -> bool {
    if patterns.is_empty() {
        return false;
    }
    if require_no_shell_operators {
        return !has_shell_control_operators(command)
            && patterns.iter().any(|pat| matches_command_prefix(command, pat));
    }
    if patterns.iter().any(|pat| matches_command_prefix(command, pat)) {
        return true;
    }
    extract_effective_command_segments(command).iter().any(|seg| {
        let norm = normalize_segment_for_prefix_match(seg);
        patterns
            .iter()
            .any(|pat| matches_command_prefix(seg, pat) || matches_command_prefix(&norm, pat))
    })
}

const DISALLOWED_SESSION_PREFIX_HEADS: &[&str] = &[
    "rm", "sh", "bash", "zsh", "dash", "cmd", "cmd.exe", "powershell", "pwsh", "sudo", "su",
    "command", "env", "exec", "node", "nodejs", "python", "python3", "perl", "ruby",
    "osascript", "deno", "bun", "npx", "xargs", "find", "make", "docker", "ssh", "curl",
    "wget", "nohup", "time", "nice", "eval", "source", ".", "ksh", "fish",
];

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
    let tokens = tokenize_shell_segment(stripped);
    if tokens.len() != 2 || tokens[1].starts_with('-') {
        return false;
    }
    let head = normalize_exec_head(&tokens[0]);
    if DISALLOWED_SESSION_PREFIX_HEADS.contains(&head.as_str()) {
        return false;
    }
    if matches!(head.as_str(), "npm" | "pnpm" | "yarn")
        && matches!(tokens[1].as_str(), "run" | "exec" | "x" | "dlx")
    {
        return false;
    }
    if head == "git"
        && tokens.get(1).is_some_and(|sub| {
            matches!(
                sub.to_ascii_lowercase().as_str(),
                "push" | "reset" | "clean" | "checkout" | "rebase"
            )
        })
    {
        return false;
    }
    true
}

pub fn suggest_command_prefix(command: &str) -> Option<String> {
    if has_shell_control_operators(command) || check_fixed_command_baseline(command).is_some() {
        return None;
    }
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let candidate = match tokens.as_slice() {
        [] => return None,
        [single] => (*single).to_string(),
        [first, second, ..] if second.starts_with('-') => format!("{first}:*"),
        [first, second, ..] => format!("{first} {second}:*"),
    };
    is_safe_session_prefix(&candidate).then_some(candidate)
}

fn check_segment_fixed_baseline(segment: &str) -> Option<FixedBaselineViolation> {
    let tokens = tokenize_shell_segment(segment);
    let (head, args) = strip_command_wrappers(&tokens)?;

    if head == "find" && args.iter().any(|arg| arg == "-delete") {
        return Some(fixed_violation(
            "fixed.destructive_rm",
            RiskCategory::DeleteData,
            "Fixed safety baseline blocks recursive deletion through find -delete",
        ));
    }

    if head == "rm" {
        let (mut has_r, mut has_f, mut targets_root, mut after_dd) = (false, false, false, false);
        for arg in args {
            if !after_dd && arg == "--" {
                after_dd = true;
                continue;
            }
            if !after_dd && arg.starts_with("--") {
                let low = arg.to_ascii_lowercase();
                if low == "--recursive" {
                    has_r = true;
                } else if low == "--force" {
                    has_f = true;
                }
            } else if !after_dd && arg.starts_with('-') && arg.len() > 1 {
                for ch in arg[1..].chars() {
                    if matches!(ch, 'r' | 'R') {
                        has_r = true;
                    } else if ch == 'f' {
                        has_f = true;
                    }
                }
            } else if arg == "/" || arg == "~" || arg.starts_with("~/") {
                targets_root = true;
            }
        }
        if has_r && (has_f || targets_root) {
            return Some(fixed_violation(
                "fixed.destructive_rm",
                RiskCategory::DeleteData,
                "Fixed safety baseline blocks destructive recursive deletion or disk-wipe commands",
            ));
        }
    }

    if head == "git" {
        let mut g = 0usize;
        while g < args.len() {
            let tok = args[g].as_str();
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
            let git_msg = "Fixed safety baseline blocks force-push, hard reset, or Git hook tampering";
            if sub == "push" {
                let mut after_dd = false;
                for arg in sub_args {
                    if !after_dd && arg == "--" {
                        after_dd = true;
                        continue;
                    }
                    let low = arg.to_ascii_lowercase();
                    let force_flag = !after_dd
                        && (low == "-f"
                            || low == "--force"
                            || low.starts_with("--force-")
                            || low.starts_with("--force="));
                    let force_ref = !arg.starts_with('-') && arg.starts_with('+') && arg.len() > 1;
                    if force_flag || force_ref {
                        return Some(fixed_violation(
                            "fixed.git_destructive",
                            RiskCategory::DeleteData,
                            git_msg,
                        ));
                    }
                }
            } else if sub == "clean" {
                let (mut has_f, mut has_d) = (false, false);
                for arg in sub_args {
                    if arg == "--" {
                        break;
                    }
                    if arg.eq_ignore_ascii_case("--force") {
                        has_f = true;
                    } else if arg.starts_with('-') && !arg.starts_with("--") {
                        for ch in arg[1..].chars() {
                            if ch == 'f' {
                                has_f = true;
                            } else if ch == 'd' {
                                has_d = true;
                            }
                        }
                    }
                }
                if has_f && has_d {
                    return Some(fixed_violation(
                        "fixed.git_destructive",
                        RiskCategory::DeleteData,
                        git_msg,
                    ));
                }
            } else if sub == "reset" && sub_args.iter().any(|a| a.eq_ignore_ascii_case("--hard")) {
                return Some(fixed_violation(
                    "fixed.git_destructive",
                    RiskCategory::DeleteData,
                    git_msg,
                ));
            }
        }
    }
    None
}

/// Fixed safety baseline for local terminal commands — NEVER auto-allowed in ANY `PermissionMode`.
pub fn check_fixed_command_baseline(command: &str) -> Option<FixedBaselineViolation> {
    let lower = normalize_command_whitespace(command).to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    for segment in extract_effective_command_segments(command) {
        if let Some(violation) = check_segment_fixed_baseline(&segment) {
            return Some(violation);
        }
    }

    if lower.contains("del /f /s /q")
        || lower.contains("remove-item -recurse -force")
        || lower.contains("mkfs.")
        || lower.contains("dd if=")
        || lower.contains(":(){:|:&};:")
    {
        return Some(fixed_violation(
            "fixed.destructive_rm",
            RiskCategory::DeleteData,
            "Fixed safety baseline blocks destructive recursive deletion or disk-wipe commands",
        ));
    }

    if lower.contains(".git/hooks")
        || lower.contains(".git\\hooks")
        || lower.contains(".git/config")
        || lower.contains(".git\\config")
    {
        return Some(fixed_violation(
            "fixed.git_destructive",
            RiskCategory::DeleteData,
            "Fixed safety baseline blocks force-push, hard reset, or Git hook/config access",
        ));
    }

    let mentions_secret = lower.contains("~/.ssh")
        || lower.contains("/.ssh/")
        || lower.contains("\\.ssh\\")
        || lower.contains("id_rsa")
        || lower.contains("id_ed25519")
        || lower.contains(".aws/credentials")
        || lower.contains("/.env")
        || lower.split_whitespace().any(|t| {
            let clean = unquote_shell_token(t).to_ascii_lowercase();
            clean == ".env" || clean.starts_with(".env.")
        });
    if mentions_secret {
        return Some(fixed_violation(
            "fixed.credential_access",
            RiskCategory::ExternalSubmit,
            "Fixed safety baseline blocks terminal access to SSH keys or .env credentials",
        ));
    }

    let exfil_sink = lower.contains("curl ") || lower.contains("wget ") || lower.contains("nc ");
    if exfil_sink
        && (lower.contains("printenv")
            || lower.contains("env |")
            || lower.contains("api_key")
            || lower.contains("secret"))
    {
        return Some(fixed_violation(
            "fixed.secret_exfiltration",
            RiskCategory::ExternalSubmit,
            "Fixed safety baseline blocks exfiltrating environment secrets over the network",
        ));
    }
    None
}

fn arg_escapes_workspace_lexically(arg: &str) -> bool {
    let clean = arg.trim();
    if clean.is_empty() {
        return false;
    }
    if clean.starts_with('/')
        || clean.starts_with('~')
        || clean.starts_with("\\\\")
        || clean == ".."
        || clean.starts_with("../")
        || clean.starts_with("..\\")
        || clean.contains("/../")
        || clean.contains("\\..\\")
        || clean.ends_with("/..")
        || clean.ends_with("\\..")
    {
        return true;
    }
    let bytes = clean.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Returns true ONLY for strictly read-only, workspace-scoped inspection commands
/// (no shell operators, no external paths, no `git branch` mutation, no `--output`/`-o`, no `rg --pre`).
pub fn is_read_only_inspection_command(command: &str) -> bool {
    if has_shell_control_operators(command) || check_fixed_command_baseline(command).is_some() {
        return false;
    }
    let tokens = tokenize_shell_segment(command);
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.contains('/') || first.contains('\\') {
        return false;
    }
    let head = first.to_ascii_lowercase();
    let args = &tokens[1..];

    for arg in args {
        if let Some((_, val)) = arg.split_once('=') {
            if arg_escapes_workspace_lexically(val) {
                return false;
            }
        } else if !arg.starts_with('-') && arg_escapes_workspace_lexically(arg) {
            return false;
        }
    }

    match head.as_str() {
        "pwd" | "whoami" | "date" => args.is_empty(),
        "ls" | "dir" | "wc" | "grep" | "head" | "tail" | "cat" | "tree" | "stat" | "file" => true,
        "rg" => !args.iter().any(|a| {
            let low = a.to_ascii_lowercase();
            low == "--pre"
                || low.starts_with("--pre=")
                || low == "--pre-glob"
                || low.starts_with("--pre-glob=")
        }),
        "git" => is_safe_plan_git_command(args),
        _ => false,
    }
}

fn is_safe_plan_git_command(args: &[String]) -> bool {
    let Some(first) = args.first() else {
        return false;
    };
    if first.starts_with('-') {
        return false;
    }
    let sub = first.to_ascii_lowercase();
    let sub_args = &args[1..];
    match sub.as_str() {
        "status" | "rev-parse" | "ls-files" => true,
        "diff" | "log" | "show" => !sub_args.iter().any(|a| {
            let low = a.to_ascii_lowercase();
            low == "-o"
                || low == "--output"
                || low.starts_with("--output=")
                || low == "--ext-diff"
                || low == "--textconv"
        }),
        "branch" => sub_args.iter().all(|a| {
            matches!(
                a.as_str(),
                "-a" | "--all"
                    | "-r"
                    | "--remotes"
                    | "-v"
                    | "-vv"
                    | "--verbose"
                    | "--list"
                    | "--show-current"
                    | "--merged"
                    | "--no-merged"
            )
        }),
        _ => false,
    }
}

fn static_sandbox_error_code(code: &str) -> &'static str {
    match code {
        "GRD-030" => "GRD-030",
        "GRD-031" => "GRD-031",
        "GRD-032" => "GRD-032",
        "GRD-034" => "GRD-034",
        "PRM-001" => "PRM-001",
        "PRM-002" => "PRM-002",
        "PRM-010" => "PRM-010",
        _ => "GRD-030",
    }
}

pub fn evaluate_workspace_action(
    workspace_root: &Path,
    mode: PermissionMode,
    config: &GlobalConfig,
    session_allowed_prefixes: &[String],
    action: WorkspaceAction<'_>,
) -> PermissionVerdict {
    match action {
        WorkspaceAction::ReadFile { path } => match resolve_sandboxed_path(workspace_root, path, false) {
            Ok(_) => PermissionVerdict::Allow,
            Err(err) => deny_verdict(
                static_sandbox_error_code(err.code()),
                err.to_string(),
                RuleLayer::Fixed,
                "fixed.path_sandbox",
            ),
        },

        WorkspaceAction::WriteFile { path } => {
            if let Err(err) = resolve_sandboxed_path(workspace_root, path, true) {
                return deny_verdict(
                    static_sandbox_error_code(err.code()),
                    err.to_string(),
                    RuleLayer::Fixed,
                    "fixed.path_sandbox",
                );
            }
            match mode {
                PermissionMode::Plan => deny_verdict(
                    "PRM-010",
                    "Plan mode is read-only and blocks all file writes. Switch to Supervised, AutoEdit, or Auto to modify files.",
                    RuleLayer::Default,
                    "perm.plan_readonly",
                ),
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
                return deny_verdict("PRM-011", "Terminal command cannot be empty", RuleLayer::Default, "perm.empty_command");
            }
            if matches_any_command_prefix(trimmed, &config.command_deny_prefixes, false) {
                return deny_verdict(
                    "GRD-032",
                    format!("Command blocked by configured deny prefix rule: {trimmed}"),
                    RuleLayer::Custom,
                    "custom.command_deny_prefix",
                );
            }
            if let Some(violation) = check_fixed_command_baseline(trimmed) {
                return deny_verdict("GRD-033", violation.reason, RuleLayer::Fixed, violation.rule_id);
            }
            match mode {
                PermissionMode::Plan if is_read_only_inspection_command(trimmed) => PermissionVerdict::Allow,
                PermissionMode::Plan => deny_verdict(
                    "PRM-012",
                    format!("Plan mode is read-only and blocks mutating or arbitrary shell command: {trimmed}"),
                    RuleLayer::Default,
                    "perm.plan_readonly_cmd",
                ),
                PermissionMode::Supervised | PermissionMode::AutoEdit => {
                    if matches_any_command_prefix(trimmed, session_allowed_prefixes, true)
                        || matches_any_command_prefix(trimmed, &config.command_allow_prefixes, true)
                    {
                        PermissionVerdict::Allow
                    } else {
                        PermissionVerdict::Ask {
                            reason: format!("{mode:?} mode requires confirmation before executing: {trimmed}"),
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
