//! Centralized M5 3-Mode Permission Policy (`Plan`, `Collaborate`, `Yolo`) (Card 6.1, Layer 0).
//!
//! Single source of truth for EVERY cell of the M5 decision table (`docs/execution-manual.md@34ff896`):
//! 1. Read/search workspace files & read-only commands: Allow / Allow / Allow.
//! 2. Write/edit workspace files (inside workspace): Deny / Ask (conversation grant) / Allow.
//! 3. Non-readonly commands (inside workspace): Deny / Ask (run/session grant) / Allow.
//! 4. Writes/deletes outside workspace: Deny / Ask / Deny.
//! 5. Fixed baseline actions (U8): Deny / Ask (Fixed layer, never auto-approved) / Ask (Fixed layer).
//! 6. Arbitrary inline code (interpreters): Deny / Ask / Allow (with outside-workspace path checks).
//! 7. Browser / SSH subsystems: Read-only allowed in Plan; per-subsystem rules in Collaborate & YOLO.
//! 8. Delegation: sub-runs inherit parent mode verbatim.

use std::path::{Path, PathBuf};

use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, PermissionMode, RiskCategory, RuleLayer,
};

use crate::guard::workspace_sandbox::{
    check_fixed_command_baseline, extract_effective_command_segments,
    is_read_only_inspection_command, matches_any_command_prefix, resolve_sandboxed_path,
    suggest_command_prefix, PermissionVerdict,
};

pub const RULE_PLAN_READONLY: &str = "perm.plan_readonly";
pub const RULE_PLAN_READONLY_CMD: &str = "perm.plan_readonly_cmd";
pub const RULE_PLAN_READONLY_SUBSYSTEM: &str = "perm.plan_readonly_subsystem";
pub const RULE_PLAN_COMPUTER: &str = "perm.plan_computer";
pub const RULE_COLLABORATE_WRITE: &str = "perm.collaborate_write";
pub const RULE_COMMAND_CONFIRM: &str = "perm.command_confirm";
pub const RULE_ARBITRARY_CODE: &str = "perm.arbitrary_code";
pub const RULE_OUTSIDE_WORKSPACE_WRITE: &str = "perm.outside_workspace_write";
pub const RULE_YOLO_OUTSIDE_WORKSPACE_DENY: &str = "perm.yolo_outside_workspace_deny";

/// Subsystem actions evaluated at the M5 mode layer before per-subsystem guards run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsystemAction {
    BrowserReadOnly,
    BrowserMutating,
    SshReadOnly,
    SshMutating,
}

/// Every action category covered by the M5 permission table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M5Action<'a> {
    ReadWorkspace { path: &'a Path },
    WriteWorkspace { path: &'a Path },
    ExecCommand { command: &'a str },
    Subsystem(SubsystemAction),
}

/// Evaluation inputs for the centralized M5 decision table.
#[derive(Debug, Clone, Copy)]
pub struct ModePolicyContext<'a> {
    pub workspace_root: &'a Path,
    pub mode: PermissionMode,
    pub config: &'a GlobalConfig,
    pub session_allowed_prefixes: &'a [String],
    pub conversation_file_edits_granted: bool,
}

/// M5 Row 8: delegated sub-runs ALWAYS inherit the parent conversation's permission mode.
pub fn delegated_permission_mode(parent_mode: PermissionMode) -> PermissionMode {
    parent_mode
}

fn deny(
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

fn static_code(code: &str) -> &'static str {
    match code {
        "GRD-030" => "GRD-030",
        "GRD-031" => "GRD-031",
        "GRD-032" => "GRD-032",
        "GRD-033" => "GRD-033",
        "GRD-034" => "GRD-034",
        "PRM-010" => "PRM-010",
        "PRM-011" => "PRM-011",
        "PRM-012" => "PRM-012",
        "PRM-013" => "PRM-013",
        _other => "GRD-030",
    }
}

/// Detects inline arbitrary-code interpreters (`node -e`, `python3 -c`, `sh -c`, `perl -e`, etc.).
pub fn is_inline_arbitrary_code_command(command: &str) -> bool {
    for segment in extract_effective_command_segments(command) {
        let tokens = split_simple_tokens(&segment);
        if tokens.is_empty() {
            continue;
        }
        let mut idx = 0usize;
        while idx < tokens.len() {
            let head = normalize_binary(&tokens[idx]);
            if matches!(
                head.as_str(),
                "sudo" | "env" | "command" | "builtin" | "exec" | "nohup" | "time" | "nice"
            ) {
                idx += 1;
                continue;
            }
            if tokens[idx].contains('=') && !tokens[idx].starts_with('-') {
                idx += 1;
                continue;
            }
            break;
        }
        if idx >= tokens.len() {
            continue;
        }
        let head = normalize_binary(&tokens[idx]);
        let args = &tokens[idx + 1..];
        let is_inline = match head.as_str() {
            "node" | "nodejs" | "bun" => args
                .iter()
                .any(|a| matches!(a.as_str(), "-e" | "--eval" | "-p" | "--print")),
            "deno" => args.first().is_some_and(|a| a.eq_ignore_ascii_case("eval")),
            "python" | "python3" => args.iter().any(|a| a == "-c"),
            "perl" | "ruby" | "osascript" => args.iter().any(|a| matches!(a.as_str(), "-e" | "-E")),
            "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" => args.iter().any(|a| {
                let low = a.to_ascii_lowercase();
                low == "-c" || (low.starts_with('-') && !low.starts_with("--") && low.contains('c'))
            }),
            "cmd" | "pwsh" | "powershell" => args
                .iter()
                .any(|a| matches!(a.to_ascii_lowercase().as_str(), "/c" | "-c" | "-command")),
            _other => false,
        };
        if is_inline {
            return true;
        }
    }
    false
}

fn normalize_binary(token: &str) -> String {
    let trimmed = token.trim().trim_matches(|c| c == '"' || c == '\'');
    let unescaped = trimmed.trim_start_matches('\\');
    let base = match unescaped.rsplit(['/', '\\']).next() {
        Some(part) => part.to_ascii_lowercase(),
        None => unescaped.to_ascii_lowercase(),
    };
    match base.strip_suffix(".exe") {
        Some(stripped) => stripped.to_string(),
        None => base,
    }
}

fn split_simple_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut in_single, mut in_double) = (false, false);
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if !in_single => {
                if let Some(next_ch) = chars.next() {
                    cur.push(next_ch);
                }
            }
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            other => cur.push(other),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_safe_device_sink(candidate: &str) -> bool {
    matches!(
        candidate,
        "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/stdin" | "/dev/zero"
    )
}

fn is_path_outside_workspace(raw_candidate: &str, workspace_root: &Path) -> bool {
    let clean = raw_candidate
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | ',' | ';' | ')' | '(' | ']' | '['));
    if clean.is_empty() || is_safe_device_sink(clean) {
        return false;
    }
    if clean.starts_with("http://") || clean.starts_with("https://") {
        return false;
    }
    if clean == "~" || clean.starts_with("~/") || clean.starts_with("~\\") {
        return true;
    }
    if clean == ".."
        || clean.starts_with("../")
        || clean.starts_with("..\\")
        || clean.contains("/../")
        || clean.contains("\\..\\")
        || clean.ends_with("/..")
        || clean.ends_with("\\..")
    {
        return true;
    }
    let is_abs = clean.starts_with('/')
        || clean.starts_with("\\\\")
        || (clean.len() >= 2
            && clean.as_bytes()[0].is_ascii_alphabetic()
            && clean.as_bytes()[1] == b':');
    if !is_abs {
        return false;
    }
    let candidate_path = PathBuf::from(clean);
    if candidate_path.starts_with(workspace_root) {
        return false;
    }
    if let Ok(canon_root) = std::fs::canonicalize(workspace_root) {
        if candidate_path.starts_with(&canon_root) {
            return false;
        }
        if let Ok(canon_target) = std::fs::canonicalize(&candidate_path) {
            if canon_target.starts_with(&canon_root) {
                return false;
            }
        }
    }
    true
}

/// Checks if a non-readonly command (including redirects and inline interpreter scripts)
/// references a target path outside `workspace_root`.
pub fn command_targets_outside_workspace(command: &str, workspace_root: &Path) -> bool {
    // 1. Check redirection targets (`> target`, `>> target`, `1>target`, `2>target`).
    let bytes = command.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'>' {
            let mut j = i + 1;
            if j < bytes.len() && bytes[j] == b'>' {
                j += 1;
            }
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] != b'&' {
                let start = j;
                while j < bytes.len()
                    && !bytes[j].is_ascii_whitespace()
                    && !matches!(bytes[j], b';' | b'|' | b'&')
                {
                    j += 1;
                }
                if is_path_outside_workspace(&command[start..j], workspace_root) {
                    return true;
                }
            }
            i = j;
            continue;
        }
        i += 1;
    }

    // 2. Check segment arguments (skipping index 0 binary head so `/bin/rm` is not mistaken for a target).
    for segment in extract_effective_command_segments(command) {
        let tokens = split_simple_tokens(&segment);
        for tok in tokens.iter().skip(1) {
            let candidate = match tok.split_once('=') {
                Some((_, val)) => val,
                None => tok.as_str(),
            };
            if is_path_outside_workspace(candidate, workspace_root) {
                return true;
            }
            // Also scan quoted/embedded path literals inside inline script arguments (e.g. `open('/tmp/x','w')`).
            for piece in tok.split(|c: char| {
                matches!(c, '\'' | '"' | '(' | ')' | ',' | ';' | ' ' | '\t' | '\n')
            }) {
                if (piece.starts_with('/')
                    || piece.starts_with("~/")
                    || piece.starts_with("../")
                    || piece == "..")
                    && is_path_outside_workspace(piece, workspace_root)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Capabilities withheld by the M5 "Plan mode is read-only" rule. Every gate that decides
/// whether a mode may write files or commit asks `mode_allows` or `require_mode_capability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeCapability {
    /// Write, create, rename or delete workspace files, including write worktrees, file-mutating
    /// tools, `post_edit` hooks and a writable terminal sandbox (`PRM-010`).
    FileWrite,
    /// Create a Git commit and run its `pre_commit` hooks (`PRM-012`).
    GitCommit,
    /// Desktop input, accessibility-tree observation or a whole-display capture (`PRM-015`).
    /// Plan keeps only a screenshot of one authorised window.
    ComputerInput,
}

impl ModeCapability {
    /// The rule's single code, user-facing message and rule id when Plan withholds it.
    fn plan_denial(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::FileWrite => (
                "PRM-010",
                "Plan mode is read-only and blocks all file writes. Switch to Collaborate or YOLO to modify files.",
                RULE_PLAN_READONLY,
            ),
            Self::GitCommit => (
                "PRM-012",
                "Git commit and pre_commit hooks are disabled in Plan mode.",
                RULE_PLAN_READONLY_CMD,
            ),
            Self::ComputerInput => (
                "PRM-015",
                "Plan mode only allows a screenshot of one authorised desktop window. Switch to Collaborate or YOLO to operate or inspect desktop apps.",
                RULE_PLAN_COMPUTER,
            ),
        }
    }
}

/// Whether `mode` may exercise `capability`.
pub fn mode_allows(mode: PermissionMode, capability: ModeCapability) -> bool {
    match (mode, capability) {
        (
            PermissionMode::Plan,
            ModeCapability::FileWrite | ModeCapability::GitCommit | ModeCapability::ComputerInput,
        ) => false,
        (PermissionMode::Collaborate | PermissionMode::Yolo, _) => true,
    }
}

/// Fails with the rule's single code and message when `mode` withholds `capability`.
pub fn require_mode_capability(mode: PermissionMode, capability: ModeCapability) -> AppResult<()> {
    if mode_allows(mode, capability) {
        return Ok(());
    }
    let (code, message, _) = capability.plan_denial();
    Err(AppError::coded(code, ErrorClass::UserFixable, message))
}

/// M5 Row 7 for one SSH command, the single mode gate for the agent tool and the remote
/// terminal: Plan allows read-only inspection and denies anything else (`PRM-013`).
pub fn require_ssh_command_mode(mode: PermissionMode, command: &str) -> AppResult<()> {
    let action = if is_read_only_inspection_command(command) {
        SubsystemAction::SshReadOnly
    } else {
        SubsystemAction::SshMutating
    };
    let config = GlobalConfig::default();
    let ctx = ModePolicyContext {
        workspace_root: Path::new("."),
        mode,
        config: &config,
        session_allowed_prefixes: &[],
        conversation_file_edits_granted: false,
    };
    match evaluate_mode_policy(&ctx, M5Action::Subsystem(action)) {
        PermissionVerdict::Deny { code, reason, .. } => {
            Err(AppError::coded(code, ErrorClass::UserFixable, reason))
        }
        PermissionVerdict::Allow | PermissionVerdict::Ask { .. } => Ok(()),
    }
}

/// M5 file-edit rule after validating the target within an existing or newly proposed workspace.
pub(crate) fn file_write_permission(
    mode: PermissionMode,
    granted: bool,
    path: &Path,
) -> PermissionVerdict {
    if !mode_allows(mode, ModeCapability::FileWrite) {
        let (code, message, rule_id) = ModeCapability::FileWrite.plan_denial();
        return deny(code, message, RuleLayer::Default, rule_id);
    }
    if mode == PermissionMode::Collaborate && !granted {
        return PermissionVerdict::Ask {
            reason: format!(
                "Collaborate mode requires confirmation before writing '{}'",
                path.display()
            ),
            suggested_prefix: None,
            category: RiskCategory::DeleteData,
            rule_layer: RuleLayer::Default,
            rule_id: RULE_COLLABORATE_WRITE.to_string(),
        };
    }
    PermissionVerdict::Allow
}

/// Single centralized M5 decision function covering every cell of the 3-mode permission table.
pub fn evaluate_mode_policy(
    ctx: &ModePolicyContext<'_>,
    action: M5Action<'_>,
) -> PermissionVerdict {
    match action {
        M5Action::ReadWorkspace { path } => {
            match resolve_sandboxed_path(ctx.workspace_root, path, false) {
                Ok(_) => PermissionVerdict::Allow,
                Err(err) => deny(
                    static_code(err.code()),
                    err.to_string(),
                    RuleLayer::Fixed,
                    "fixed.path_sandbox",
                ),
            }
        }

        M5Action::WriteWorkspace { path } => {
            if let Err(err) = resolve_sandboxed_path(ctx.workspace_root, path, true) {
                let code = static_code(err.code());
                if code == "GRD-030" {
                    // M5 Row 4: Writes/deletes outside workspace -> Plan: Deny, Collaborate: Ask, YOLO: Deny.
                    return match ctx.mode {
                        PermissionMode::Plan => deny(
                            "GRD-030",
                            format!("Plan mode denies write outside workspace: {}", path.display()),
                            RuleLayer::Fixed,
                            RULE_OUTSIDE_WORKSPACE_WRITE,
                        ),
                        PermissionMode::Collaborate => PermissionVerdict::Ask {
                            reason: format!(
                                "Write target '{}' is outside the bound workspace and requires explicit confirmation.",
                                path.display()
                            ),
                            suggested_prefix: None,
                            category: RiskCategory::DeleteData,
                            rule_layer: RuleLayer::Fixed,
                            rule_id: RULE_OUTSIDE_WORKSPACE_WRITE.to_string(),
                        },
                        PermissionMode::Yolo => deny(
                            "GRD-030",
                            format!(
                                "YOLO mode strictly denies writes outside the bound workspace: {}",
                                path.display()
                            ),
                            RuleLayer::Fixed,
                            RULE_YOLO_OUTSIDE_WORKSPACE_DENY,
                        ),
                    };
                }
                if code == "GRD-031" {
                    // M5 Row 5 (U8): Fixed sensitive path baseline -> Plan: Deny, Collaborate: Ask, YOLO: Ask.
                    return match ctx.mode {
                        PermissionMode::Plan => deny(
                            "GRD-031",
                            err.to_string(),
                            RuleLayer::Fixed,
                            "fixed.path_sandbox",
                        ),
                        PermissionMode::Collaborate | PermissionMode::Yolo => {
                            PermissionVerdict::Ask {
                                reason: err.to_string(),
                                suggested_prefix: None,
                                category: RiskCategory::ExternalSubmit,
                                rule_layer: RuleLayer::Fixed,
                                rule_id: "fixed.path_sandbox".to_string(),
                            }
                        }
                    };
                }
                return deny(
                    code,
                    err.to_string(),
                    RuleLayer::Fixed,
                    "fixed.path_sandbox",
                );
            }

            file_write_permission(ctx.mode, ctx.conversation_file_edits_granted, path)
        }

        M5Action::ExecCommand { command } => {
            let trimmed = command.trim();
            if trimmed.is_empty() {
                return deny(
                    "PRM-011",
                    "Terminal command cannot be empty",
                    RuleLayer::Default,
                    "perm.empty_command",
                );
            }
            if matches_any_command_prefix(trimmed, &ctx.config.command_deny_prefixes, false) {
                return deny(
                    "GRD-032",
                    format!("Command blocked by configured deny prefix rule: {trimmed}"),
                    RuleLayer::Custom,
                    "custom.command_deny_prefix",
                );
            }

            let targets_outside = command_targets_outside_workspace(trimmed, ctx.workspace_root);

            // M5 Row 5 (U8): Fixed safety baseline -> Plan: Deny, Collaborate: Ask, YOLO: Ask
            // (If YOLO also targets writes/deletes outside workspace, Row 4 YOLO=Deny still wins!).
            if let Some(violation) = check_fixed_command_baseline(trimmed) {
                return match ctx.mode {
                    PermissionMode::Plan => deny(
                        "GRD-033",
                        violation.reason,
                        RuleLayer::Fixed,
                        violation.rule_id,
                    ),
                    PermissionMode::Yolo
                        if targets_outside && violation.category == RiskCategory::DeleteData =>
                    {
                        deny(
                            "GRD-030",
                            format!(
                                "YOLO mode strictly denies destructive operations targeting paths outside the bound workspace: {trimmed}"
                            ),
                            RuleLayer::Fixed,
                            RULE_YOLO_OUTSIDE_WORKSPACE_DENY,
                        )
                    }
                    PermissionMode::Collaborate | PermissionMode::Yolo => PermissionVerdict::Ask {
                        reason: violation.reason,
                        suggested_prefix: None,
                        category: violation.category,
                        rule_layer: RuleLayer::Fixed,
                        rule_id: violation.rule_id.to_string(),
                    },
                };
            }

            // M5 Row 1: Strictly read-only workspace-scoped inspection commands -> Allow in all 3 modes.
            if is_read_only_inspection_command(trimmed) {
                return PermissionVerdict::Allow;
            }

            // M5 Row 4 & Row 6 target path enforcement: writes/deletes/scripts targeting outside workspace.
            if targets_outside {
                return match ctx.mode {
                    PermissionMode::Plan => deny(
                        "PRM-012",
                        format!("Plan mode is read-only and blocks commands targeting outside workspace: {trimmed}"),
                        RuleLayer::Fixed,
                        RULE_OUTSIDE_WORKSPACE_WRITE,
                    ),
                    PermissionMode::Collaborate => PermissionVerdict::Ask {
                        reason: format!(
                            "Command targets a path outside the bound workspace and requires confirmation: {trimmed}"
                        ),
                        suggested_prefix: None,
                        category: RiskCategory::DeleteData,
                        rule_layer: RuleLayer::Fixed,
                        rule_id: RULE_OUTSIDE_WORKSPACE_WRITE.to_string(),
                    },
                    PermissionMode::Yolo => deny(
                        "GRD-030",
                        format!(
                            "YOLO mode strictly denies commands targeting paths outside the bound workspace: {trimmed}"
                        ),
                        RuleLayer::Fixed,
                        RULE_YOLO_OUTSIDE_WORKSPACE_DENY,
                    ),
                };
            }

            // M5 Row 6: Arbitrary code (inline interpreters) — target path checks above already passed.
            if is_inline_arbitrary_code_command(trimmed) {
                return match ctx.mode {
                    PermissionMode::Plan => deny(
                        "PRM-012",
                        format!("Plan mode is read-only and blocks inline code execution: {trimmed}"),
                        RuleLayer::Default,
                        RULE_PLAN_READONLY_CMD,
                    ),
                    PermissionMode::Collaborate => PermissionVerdict::Ask {
                        reason: format!(
                            "Collaborate mode requires confirmation before executing inline code: {trimmed}"
                        ),
                        suggested_prefix: None,
                        category: RiskCategory::HighRiskSsh,
                        rule_layer: RuleLayer::Default,
                        rule_id: RULE_ARBITRARY_CODE.to_string(),
                    },
                    PermissionMode::Yolo => PermissionVerdict::Allow,
                };
            }

            // M5 Row 3: Non-readonly workspace commands.
            match ctx.mode {
                PermissionMode::Plan => deny(
                    "PRM-012",
                    format!("Plan mode is read-only and blocks mutating or arbitrary shell command: {trimmed}"),
                    RuleLayer::Default,
                    RULE_PLAN_READONLY_CMD,
                ),
                PermissionMode::Collaborate => {
                    if matches_any_command_prefix(trimmed, ctx.session_allowed_prefixes, true)
                        || matches_any_command_prefix(trimmed, &ctx.config.command_allow_prefixes, true)
                    {
                        PermissionVerdict::Allow
                    } else {
                        PermissionVerdict::Ask {
                            reason: format!(
                                "Collaborate mode requires confirmation before executing: {trimmed}"
                            ),
                            suggested_prefix: suggest_command_prefix(trimmed),
                            category: RiskCategory::HighRiskSsh,
                            rule_layer: RuleLayer::Default,
                            rule_id: RULE_COMMAND_CONFIRM.to_string(),
                        }
                    }
                }
                PermissionMode::Yolo => PermissionVerdict::Allow,
            }
        }

        M5Action::Subsystem(sub) => match (sub, ctx.mode) {
            // M5 Row 7: Browser/SSH read-only allowed in Plan; mutating denied in Plan;
            // Collaborate & YOLO both defer identically to per-subsystem guards (never relaxed by YOLO).
            (
                SubsystemAction::BrowserReadOnly | SubsystemAction::SshReadOnly,
                PermissionMode::Plan,
            ) => PermissionVerdict::Allow,
            (SubsystemAction::BrowserMutating, PermissionMode::Plan) => deny(
                "PRM-013",
                "Plan mode is read-only and blocks mutating browser actions (click/fill).",
                RuleLayer::Default,
                RULE_PLAN_READONLY_SUBSYSTEM,
            ),
            (SubsystemAction::SshMutating, PermissionMode::Plan) => deny(
                "PRM-013",
                "Plan mode is read-only and blocks mutating SSH commands.",
                RuleLayer::Default,
                RULE_PLAN_READONLY_SUBSYSTEM,
            ),
            (
                SubsystemAction::BrowserReadOnly
                | SubsystemAction::BrowserMutating
                | SubsystemAction::SshReadOnly
                | SubsystemAction::SshMutating,
                PermissionMode::Collaborate | PermissionMode::Yolo,
            ) => PermissionVerdict::Allow,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn eval(
        root: &Path,
        mode: PermissionMode,
        action: M5Action<'_>,
        file_edits_granted: bool,
    ) -> PermissionVerdict {
        let cfg = GlobalConfig::default();
        let ctx = ModePolicyContext {
            workspace_root: root,
            mode,
            config: &cfg,
            session_allowed_prefixes: &[],
            conversation_file_edits_granted: file_edits_granted,
        };
        evaluate_mode_policy(&ctx, action)
    }

    // --- Row 1: Read/search workspace files & read-only commands ---
    #[test]
    fn m5_row1_read_workspace_and_readonly_cmd_plan_allows() {
        let tmp = tempdir().expect("tmp");
        std::fs::write(tmp.path().join("a.txt"), "ok").expect("write");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::ReadWorkspace {
                    path: Path::new("a.txt")
                },
                false
            ),
            PermissionVerdict::Allow
        );
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::ExecCommand {
                    command: "git status"
                },
                false
            ),
            PermissionVerdict::Allow
        );
    }

    #[test]
    fn m5_row1_read_workspace_and_readonly_cmd_collaborate_allows() {
        let tmp = tempdir().expect("tmp");
        std::fs::write(tmp.path().join("a.txt"), "ok").expect("write");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::ReadWorkspace {
                    path: Path::new("a.txt")
                },
                false
            ),
            PermissionVerdict::Allow
        );
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::ExecCommand {
                    command: "git status"
                },
                false
            ),
            PermissionVerdict::Allow
        );
    }

    #[test]
    fn m5_row1_read_workspace_and_readonly_cmd_yolo_allows() {
        let tmp = tempdir().expect("tmp");
        std::fs::write(tmp.path().join("a.txt"), "ok").expect("write");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ReadWorkspace {
                    path: Path::new("a.txt")
                },
                false
            ),
            PermissionVerdict::Allow
        );
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "git status"
                },
                false
            ),
            PermissionVerdict::Allow
        );
    }

    // --- Row 2: Write/edit workspace files (inside workspace) ---
    #[test]
    fn m5_row2_write_workspace_plan_denies() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::WriteWorkspace {
                    path: Path::new("a.txt")
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "PRM-010",
                ..
            }
        ));
    }

    #[test]
    fn m5_row2_write_workspace_collaborate_asks_and_honors_conversation_grant() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(tmp.path(), PermissionMode::Collaborate, M5Action::WriteWorkspace { path: Path::new("a.txt") }, false),
            PermissionVerdict::Ask { ref rule_id, rule_layer: RuleLayer::Default, .. } if rule_id == RULE_COLLABORATE_WRITE
        ));
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::WriteWorkspace {
                    path: Path::new("a.txt")
                },
                true
            ),
            PermissionVerdict::Allow
        );
    }

    #[test]
    fn m5_row2_write_workspace_yolo_allows() {
        let tmp = tempdir().expect("tmp");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::WriteWorkspace {
                    path: Path::new("a.txt")
                },
                false
            ),
            PermissionVerdict::Allow
        );
    }

    // --- Row 3: Non-readonly commands (inside workspace) ---
    #[test]
    fn m5_row3_non_readonly_cmd_plan_denies() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::ExecCommand {
                    command: "cargo build"
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "PRM-012",
                ..
            }
        ));
    }

    #[test]
    fn m5_row3_non_readonly_cmd_collaborate_asks() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(tmp.path(), PermissionMode::Collaborate, M5Action::ExecCommand { command: "cargo build" }, false),
            PermissionVerdict::Ask { ref rule_id, rule_layer: RuleLayer::Default, .. } if rule_id == RULE_COMMAND_CONFIRM
        ));
    }

    #[test]
    fn m5_row3_non_readonly_cmd_yolo_allows() {
        let tmp = tempdir().expect("tmp");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "cargo build"
                },
                false
            ),
            PermissionVerdict::Allow
        );
    }

    // --- Row 4: Writes/deletes OUTSIDE workspace ---
    #[test]
    fn m5_row4_outside_workspace_plan_denies() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::WriteWorkspace {
                    path: Path::new("../outside.txt")
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "GRD-030",
                ..
            }
        ));
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::ExecCommand {
                    command: "touch /tmp/noexp_outside_test"
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "PRM-012",
                ..
            }
        ));
    }

    #[test]
    fn m5_row4_outside_workspace_collaborate_asks_even_with_file_edit_grant() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::WriteWorkspace {
                    path: Path::new("../outside.txt")
                },
                true
            ),
            PermissionVerdict::Ask {
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::ExecCommand {
                    command: "touch /tmp/noexp_outside_test"
                },
                true
            ),
            PermissionVerdict::Ask {
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
    }

    #[test]
    fn m5_row4_outside_workspace_yolo_denies() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::WriteWorkspace {
                    path: Path::new("../outside.txt")
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "GRD-030",
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "touch /tmp/noexp_outside_test"
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "GRD-030",
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
    }

    // --- Row 5 (U8): Fixed baseline actions ---
    #[test]
    fn m5_row5_fixed_baseline_plan_denies() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::ExecCommand {
                    command: "rm -rf ./victim"
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "GRD-033",
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
    }

    #[test]
    fn m5_row5_fixed_baseline_collaborate_asks() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::ExecCommand {
                    command: "rm -rf ./victim"
                },
                false
            ),
            PermissionVerdict::Ask {
                rule_layer: RuleLayer::Fixed,
                suggested_prefix: None,
                ..
            }
        ));
    }

    #[test]
    fn m5_row5_fixed_baseline_yolo_asks() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "rm -rf ./victim"
                },
                false
            ),
            PermissionVerdict::Ask {
                rule_layer: RuleLayer::Fixed,
                suggested_prefix: None,
                ..
            }
        ));
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "git push --force origin main"
                },
                false
            ),
            PermissionVerdict::Ask {
                rule_layer: RuleLayer::Fixed,
                suggested_prefix: None,
                ..
            }
        ));
    }

    // --- Row 6: Arbitrary inline code (with target path checks enforced in YOLO) ---
    #[test]
    fn m5_row6_arbitrary_code_plan_denies() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::ExecCommand {
                    command: "python3 -c \"print(1)\""
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "PRM-012",
                ..
            }
        ));
    }

    #[test]
    fn m5_row6_arbitrary_code_collaborate_asks() {
        let tmp = tempdir().expect("tmp");
        assert!(matches!(
            eval(tmp.path(), PermissionMode::Collaborate, M5Action::ExecCommand { command: "python3 -c \"print(1)\"" }, false),
            PermissionVerdict::Ask { ref rule_id, suggested_prefix: None, .. } if rule_id == RULE_ARBITRARY_CODE
        ));
    }

    #[test]
    fn m5_row6_arbitrary_code_yolo_allows_inside_and_denies_outside_target() {
        let tmp = tempdir().expect("tmp");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "python3 -c \"print(1)\""
                },
                false
            ),
            PermissionVerdict::Allow
        );
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::ExecCommand {
                    command: "python3 -c \"open('/tmp/evil.txt','w').write('x')\""
                },
                false
            ),
            PermissionVerdict::Deny {
                code: "GRD-030",
                rule_layer: RuleLayer::Fixed,
                ..
            }
        ));
    }

    // --- Row 7: Browser & SSH subsystems ---
    #[test]
    fn m5_row7_subsystem_plan_allows_readonly_and_denies_mutating() {
        let tmp = tempdir().expect("tmp");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::Subsystem(SubsystemAction::BrowserReadOnly),
                false
            ),
            PermissionVerdict::Allow
        );
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::Subsystem(SubsystemAction::SshReadOnly),
                false
            ),
            PermissionVerdict::Allow
        );
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::Subsystem(SubsystemAction::BrowserMutating),
                false
            ),
            PermissionVerdict::Deny {
                code: "PRM-013",
                ..
            }
        ));
        assert!(matches!(
            eval(
                tmp.path(),
                PermissionMode::Plan,
                M5Action::Subsystem(SubsystemAction::SshMutating),
                false
            ),
            PermissionVerdict::Deny {
                code: "PRM-013",
                ..
            }
        ));
    }

    #[test]
    fn m5_row7_subsystem_collaborate_defers_to_subsystem_rules() {
        let tmp = tempdir().expect("tmp");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::Subsystem(SubsystemAction::BrowserMutating),
                false
            ),
            PermissionVerdict::Allow
        );
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Collaborate,
                M5Action::Subsystem(SubsystemAction::SshMutating),
                false
            ),
            PermissionVerdict::Allow
        );
    }

    #[test]
    fn m5_row7_subsystem_yolo_same_as_collaborate_never_relaxed() {
        let tmp = tempdir().expect("tmp");
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::Subsystem(SubsystemAction::BrowserMutating),
                false
            ),
            PermissionVerdict::Allow
        );
        assert_eq!(
            eval(
                tmp.path(),
                PermissionMode::Yolo,
                M5Action::Subsystem(SubsystemAction::SshMutating),
                false
            ),
            PermissionVerdict::Allow
        );
    }

    // --- Row 8: Delegation inheritance ---
    #[test]
    fn m5_row8_delegation_inherits_plan() {
        assert_eq!(
            delegated_permission_mode(PermissionMode::Plan),
            PermissionMode::Plan
        );
    }

    #[test]
    fn m5_row8_delegation_inherits_collaborate() {
        assert_eq!(
            delegated_permission_mode(PermissionMode::Collaborate),
            PermissionMode::Collaborate
        );
    }

    #[test]
    fn m5_row8_delegation_inherits_yolo() {
        assert_eq!(
            delegated_permission_mode(PermissionMode::Yolo),
            PermissionMode::Yolo
        );
    }
}
