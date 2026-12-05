//! 职责：四档权限矩阵工作区沙箱（逐级 `symlink_metadata` 路径解析、敏感文件门禁）与命令前缀/高危基线审查。
//! 边界与依赖：位于 `crates/core/src/guard`（Layer 0），仅依赖 `std`、`dunce` 与 `kernel`。
//! 核心不变量/约束：严禁绕过 `FixedBaselineViolation`；含 shell 操作符的命令一律禁止通过前缀白名单自动放行。

use std::path::{Component, Path, PathBuf};

use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, PermissionMode, RiskCategory, RuleLayer,
};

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

/// Fixed baseline violation that can NEVER be bypassed in any `PermissionMode` (including `Yolo`).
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

/// Validates terminal `cwd` against the conversation's bound workspace (`GRD-034` when unbound).
pub fn resolve_terminal_cwd(
    bound_workspace: Option<&Path>,
    requested_cwd: Option<&str>,
) -> AppResult<Option<PathBuf>> {
    match (
        bound_workspace,
        requested_cwd.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (None, Some(raw)) => Err(AppError::coded(
            "GRD-034",
            ErrorClass::UserFixable,
            format!(
                "Arbitrary terminal cwd '{raw}' is rejected when no project workspace is bound"
            ),
        )),
        (None, None) => Ok(None),
        (Some(root), None) => Ok(Some(root.to_path_buf())),
        (Some(root), Some(raw)) => Ok(Some(resolve_sandboxed_path(root, Path::new(raw), false)?)),
    }
}

/// Resolves `raw_target` strictly inside `workspace_root`, rejecting traversal, escaping symlinks,
/// and Fixed-protected secret/Git internal files (`GRD-030` / `GRD-031`).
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

/// Canonical identity for existing or reserved workspace paths; no filesystem writes.
pub fn normalized_workspace_path(path: &Path) -> AppResult<PathBuf> {
    if !path.is_absolute() {
        return Err(AppError::InvalidInput(
            "Workspace path must be absolute".into(),
        ));
    }
    match dunce::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            resolve_path_step_by_step(path, 0)
        }
        Err(error) => Err(error.into()),
    }
}

fn resolve_path_step_by_step(path: &Path, depth: usize) -> AppResult<PathBuf> {
    if depth > MAX_SYMLINK_DEPTH {
        return Err(AppError::coded(
            "GRD-030",
            ErrorClass::UserFixable,
            format!(
                "Symlink resolution exceeded depth limit for '{}'",
                path.display()
            ),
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
                if std::fs::symlink_metadata(&current)
                    .is_ok_and(|meta| meta.file_type().is_symlink())
                {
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
                        current.pop();
                        current.join(link_target)
                    };
                    for remaining in &components[idx + 1..] {
                        rebased.push(remaining.as_os_str());
                    }
                    return resolve_path_step_by_step(&rebased, depth + 1);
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
    if parts.iter().any(|p| {
        matches!(
            p.as_str(),
            ".ssh" | ".aws" | ".gnupg" | ".kube" | ".docker" | ".password-store"
        )
    }) || parts.windows(2).any(|p| p == ["library", "keychains"])
        || parts
            .windows(4)
            .any(|p| p == ["appdata", "roaming", "microsoft", "protect"])
    {
        return Some(format!(
            "Fixed safety baseline blocks access to sensitive credential directory '{}'",
            rel_path.display()
        ));
    }
    if parts.len() >= 2
        && parts[0] == ".git"
        && matches!(parts[1].as_str(), "config" | "credentials" | "hooks")
    {
        return Some(format!(
            "Fixed safety baseline blocks access to sensitive Git internal path '{}'",
            rel_path.display()
        ));
    }
    let file_name = parts.last()?;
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
    ) || [".pem", ".key", ".p12", ".pfx"]
        .iter()
        .any(|ext| file_name.ends_with(ext));
    (is_env_file || is_secret_file).then(|| {
        format!(
            "Fixed safety baseline blocks access to sensitive secret file '{}'",
            rel_path.display()
        )
    })
}

pub fn normalize_command_whitespace(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns true if the command contains ANY shell chaining, backgrounding (`&`), subshell, or redirection.
pub fn has_shell_control_operators(command: &str) -> bool {
    let t = command.trim();
    t.contains(['&', ';', '|', '`', '>', '<', '\n', '\r']) || t.contains("$(")
}

fn unquote_shell_token(tok: &str) -> String {
    let t = tok.trim();
    let stripped = if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        &t[1..t.len() - 1]
    } else {
        t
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

pub(crate) fn tokenize_shell_segment(segment: &str) -> Vec<String> {
    let (mut tokens, mut current) = (Vec::new(), String::new());
    let (mut in_single, mut in_double) = (false, false);
    let mut chars = segment.chars();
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
        let Some((inner, tail)) = after.split_once('`') else {
            break;
        };
        collect_command_segments_recursive(inner, depth + 1, out);
        rest = tail;
    }

    let bytes = cmd.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        if bytes[i] == b'$' && bytes[i + 1] == b'(' {
            let (start, mut paren_depth, mut j) = (i + 2, 1usize, i + 2);
            while j < bytes.len() && paren_depth > 0 {
                match bytes[j] {
                    b'(' => paren_depth += 1,
                    b')' => paren_depth -= 1,
                    _ => {}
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

    let (mut seg_start, mut in_single, mut in_double) = (0usize, false, false);
    let mut raw_segments: Vec<&str> = Vec::new();
    for (k, &b) in bytes.iter().enumerate() {
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double && matches!(b, b';' | b'|' | b'&' | b'\n' | b'\r') {
            raw_segments.push(&cmd[seg_start..k]);
            seg_start = k + 1;
        }
    }
    if seg_start <= cmd.len() {
        raw_segments.push(&cmd[seg_start..]);
    }
    for seg in raw_segments
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.push(seg.to_string());
        let tokens = tokenize_shell_segment(seg);
        if let Some(inner_script) = unwrap_shell_c_payload(&tokens) {
            collect_command_segments_recursive(&inner_script, depth + 1, out);
        }
    }
}

pub(crate) fn strip_command_wrappers(tokens: &[String]) -> Option<(String, &[String])> {
    let mut idx = 0usize;
    while idx < tokens.len() {
        let head = normalize_exec_head(&tokens[idx]);
        if matches!(
            head.as_str(),
            "sudo" | "env" | "command" | "builtin" | "exec" | "nohup" | "time" | "nice"
        ) {
            idx += 1;
            while idx < tokens.len() && tokens[idx].starts_with('-') {
                let takes_val = matches!(tokens[idx].as_str(), "-u" | "-g" | "-C" | "-n");
                idx += 1 + usize::from(takes_val && idx + 1 < tokens.len());
            }
            continue;
        }
        if tokens[idx].contains('=') && !tokens[idx].starts_with('-') {
            idx += 1;
            continue;
        }
        break;
    }
    (idx < tokens.len()).then(|| (normalize_exec_head(&tokens[idx]), &tokens[idx + 1..]))
}

fn unwrap_shell_c_payload(tokens: &[String]) -> Option<String> {
    let (head, args) = strip_command_wrappers(tokens)?;
    let is_posix_shell = matches!(
        head.as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish"
    );
    let is_win_shell = matches!(head.as_str(), "cmd" | "pwsh" | "powershell");
    if !is_posix_shell && !is_win_shell {
        return None;
    }
    for (i, arg) in args.iter().enumerate() {
        let low = arg.to_ascii_lowercase();
        let is_c = if is_posix_shell {
            low == "-c" || (low.starts_with('-') && !low.starts_with("--") && low.contains('c'))
        } else {
            matches!(low.as_str(), "/c" | "-c" | "-command")
        };
        if is_c {
            if let Some(script) = args.get(i + 1) {
                return Some(script.clone());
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
    std::iter::once(head)
        .chain(args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Claude Code style command prefix matcher (e.g. `"pnpm test:*"`, `"cargo test:*"`, `"git status"`).
pub fn matches_command_prefix(command: &str, raw_pattern: &str) -> bool {
    let (cmd, pat) = (normalize_command_whitespace(command), raw_pattern.trim());
    if cmd.is_empty() || pat.is_empty() {
        return false;
    }
    let (prefix_core, allow_args) =
        if let Some(s) = pat.strip_suffix(":*").or_else(|| pat.strip_suffix('*')) {
            (normalize_command_whitespace(s), true)
        } else {
            (normalize_command_whitespace(pat), false)
        };
    !prefix_core.is_empty()
        && (cmd == prefix_core
            || (allow_args
                && cmd
                    .strip_prefix(&prefix_core)
                    .is_some_and(|r| r.starts_with(' '))))
}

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
            && patterns
                .iter()
                .any(|pat| matches_command_prefix(command, pat));
    }
    patterns
        .iter()
        .any(|pat| matches_command_prefix(command, pat))
        || extract_effective_command_segments(command)
            .iter()
            .any(|seg| {
                let norm = normalize_segment_for_prefix_match(seg);
                patterns.iter().any(|pat| {
                    matches_command_prefix(seg, pat) || matches_command_prefix(&norm, pat)
                })
            })
}

const DISALLOWED_SESSION_PREFIX_HEADS: &[&str] = &[
    "rm",
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "cmd",
    "cmd.exe",
    "powershell",
    "pwsh",
    "sudo",
    "su",
    "command",
    "env",
    "exec",
    "nohup",
    "time",
    "nice",
    "eval",
    "source",
    ".",
    "node",
    "nodejs",
    "python",
    "python3",
    "perl",
    "ruby",
    "osascript",
    "deno",
    "bun",
    "npx",
    "xargs",
    "find",
    "make",
    "docker",
    "ssh",
    "curl",
    "wget",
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
    !(head == "git"
        && matches!(
            tokens[1].to_ascii_lowercase().as_str(),
            "push" | "reset" | "clean" | "checkout" | "rebase"
        ))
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

fn has_short_flag(arg: &str, ch: char) -> bool {
    arg.starts_with('-') && !arg.starts_with("--") && arg.len() > 1 && arg[1..].contains(ch)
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
            } else if !after_dd && arg.starts_with('-') {
                has_r |= arg.eq_ignore_ascii_case("--recursive")
                    || has_short_flag(arg, 'r')
                    || has_short_flag(arg, 'R');
                has_f |= arg.eq_ignore_ascii_case("--force") || has_short_flag(arg, 'f');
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
            if matches!(args[g].as_str(), "-C" | "-c" | "--git-dir" | "--work-tree") {
                g += 2;
            } else if args[g].starts_with('-') {
                g += 1;
            } else {
                break;
            }
        }
        if let Some(sub_raw) = args.get(g) {
            let (sub, sub_args) = (sub_raw.to_ascii_lowercase(), &args[g + 1..]);
            let git_msg =
                "Fixed safety baseline blocks force-push, hard reset, or Git hook tampering";
            let destructive = match sub.as_str() {
                "push" => {
                    let mut after_dd = false;
                    sub_args.iter().any(|arg| {
                        if !after_dd && arg == "--" {
                            after_dd = true;
                            return false;
                        }
                        let low = arg.to_ascii_lowercase();
                        (!after_dd
                            && (low == "-f"
                                || low == "--force"
                                || low.starts_with("--force-")
                                || low.starts_with("--force=")))
                            || (!arg.starts_with('-') && arg.starts_with('+') && arg.len() > 1)
                    })
                }
                "clean" => {
                    let pre_dd: Vec<&String> =
                        sub_args.iter().take_while(|a| a.as_str() != "--").collect();
                    let has_f = pre_dd
                        .iter()
                        .any(|a| a.eq_ignore_ascii_case("--force") || has_short_flag(a, 'f'));
                    let has_d = pre_dd.iter().any(|a| has_short_flag(a, 'd'));
                    has_f && has_d
                }
                "reset" => sub_args.iter().any(|a| a.eq_ignore_ascii_case("--hard")),
                _ => false,
            };
            if destructive {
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
    if [
        "del /f /s /q",
        "remove-item -recurse -force",
        "mkfs.",
        "dd if=",
        ":(){:|:&};:",
    ]
    .iter()
    .any(|pat| lower.contains(pat))
    {
        return Some(fixed_violation(
            "fixed.destructive_rm",
            RiskCategory::DeleteData,
            "Fixed safety baseline blocks destructive recursive deletion or disk-wipe commands",
        ));
    }
    if [".git/hooks", ".git\\hooks", ".git/config", ".git\\config"]
        .iter()
        .any(|pat| lower.contains(pat))
    {
        return Some(fixed_violation(
            "fixed.git_destructive",
            RiskCategory::DeleteData,
            "Fixed safety baseline blocks force-push, hard reset, or Git hook/config access",
        ));
    }
    let mentions_secret = [
        "~/.ssh",
        "/.ssh/",
        "\\.ssh\\",
        "id_rsa",
        "id_ed25519",
        ".aws/credentials",
        "/.env",
    ]
    .iter()
    .any(|pat| lower.contains(pat))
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
    if ["curl ", "wget ", "nc "].iter().any(|s| lower.contains(s))
        && ["printenv", "env |", "api_key", "secret"]
            .iter()
            .any(|s| lower.contains(s))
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
    clean.starts_with('/')
        || clean.starts_with('~')
        || clean.starts_with("\\\\")
        || clean == ".."
        || clean.starts_with("../")
        || clean.starts_with("..\\")
        || clean.contains("/../")
        || clean.contains("\\..\\")
        || clean.ends_with("/..")
        || clean.ends_with("\\..")
        || (clean.len() >= 2
            && clean.as_bytes()[0].is_ascii_alphabetic()
            && clean.as_bytes()[1] == b':')
}

/// Returns true ONLY for strictly read-only, workspace-scoped inspection commands.
pub fn is_read_only_inspection_command(command: &str) -> bool {
    if has_shell_control_operators(command) || check_fixed_command_baseline(command).is_some() {
        return false;
    }
    let tokens = tokenize_shell_segment(command);
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.contains(['/', '\\']) {
        return false;
    }
    let args = &tokens[1..];
    for arg in args {
        let escaped = match arg.split_once('=') {
            Some((_, val)) => arg_escapes_workspace_lexically(val),
            None => !arg.starts_with('-') && arg_escapes_workspace_lexically(arg),
        };
        if escaped {
            return false;
        }
    }
    match first.to_ascii_lowercase().as_str() {
        "pwd" | "whoami" | "date" => args.is_empty(),
        "ls" | "dir" | "wc" | "grep" | "head" | "tail" | "cat" | "tree" | "stat" | "file" => true,
        "rg" => !args.iter().any(|a| {
            let low = a.to_ascii_lowercase();
            matches!(low.as_str(), "--pre" | "--pre-glob")
                || low.starts_with("--pre=")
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
    let sub_args = &args[1..];
    match first.to_ascii_lowercase().as_str() {
        "status" | "rev-parse" | "ls-files" => true,
        "diff" | "log" | "show" => !sub_args.iter().any(|a| {
            let low = a.to_ascii_lowercase();
            matches!(
                low.as_str(),
                "-o" | "--output" | "--ext-diff" | "--textconv"
            ) || low.starts_with("--output=")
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

pub fn evaluate_workspace_action(
    workspace_root: &Path,
    mode: PermissionMode,
    config: &GlobalConfig,
    session_allowed_prefixes: &[String],
    action: WorkspaceAction<'_>,
) -> PermissionVerdict {
    evaluate_workspace_action_with_grants(
        workspace_root,
        mode,
        config,
        session_allowed_prefixes,
        false,
        action,
    )
}

pub fn evaluate_workspace_action_with_grants(
    workspace_root: &Path,
    mode: PermissionMode,
    config: &GlobalConfig,
    session_allowed_prefixes: &[String],
    conversation_file_edits_granted: bool,
    action: WorkspaceAction<'_>,
) -> PermissionVerdict {
    let ctx = crate::guard::mode_policy::ModePolicyContext {
        workspace_root,
        mode,
        config,
        session_allowed_prefixes,
        conversation_file_edits_granted,
    };
    let m5_action = match action {
        WorkspaceAction::ReadFile { path } => {
            crate::guard::mode_policy::M5Action::ReadWorkspace { path }
        }
        WorkspaceAction::WriteFile { path } => {
            crate::guard::mode_policy::M5Action::WriteWorkspace { path }
        }
        WorkspaceAction::ExecCommand { command } => {
            crate::guard::mode_policy::M5Action::ExecCommand { command }
        }
    };
    crate::guard::mode_policy::evaluate_mode_policy(&ctx, m5_action)
}
