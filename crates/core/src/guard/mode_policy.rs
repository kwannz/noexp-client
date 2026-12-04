//! 职责：集中式 M5 三态权限策略表（`Plan`、`Collaborate`、`Yolo`，Layer 0）。
//! 边界与依赖：位于 `crates/core/src/guard`，仅依赖 `kernel` 与同层 `workspace_sandbox`。
//! 核心不变量/约束：`Plan` 对一切写文件、提交、变异命令与桌面控制默认拒绝；固定高危基线在任何模式下永不自动静默放行；`Yolo` 严格拒绝工作区外写删。

use std::path::{Path, PathBuf};

use kernel::{
    AppError, AppResult, ErrorClass, GlobalConfig, PermissionMode, RiskCategory, RuleLayer,
};

use crate::guard::workspace_sandbox::{
    check_fixed_command_baseline, extract_effective_command_segments,
    is_read_only_inspection_command, matches_any_command_prefix, resolve_sandboxed_path,
    strip_command_wrappers, suggest_command_prefix, tokenize_shell_segment, PermissionVerdict,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsystemAction {
    BrowserReadOnly,
    BrowserMutating,
    SshReadOnly,
    SshMutating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M5Action<'a> {
    ReadWorkspace { path: &'a Path },
    WriteWorkspace { path: &'a Path },
    ExecCommand { command: &'a str },
    Subsystem(SubsystemAction),
}

#[derive(Debug, Clone, Copy)]
pub struct ModePolicyContext<'a> {
    pub workspace_root: &'a Path,
    pub mode: PermissionMode,
    pub config: &'a GlobalConfig,
    pub session_allowed_prefixes: &'a [String],
    pub conversation_file_edits_granted: bool,
}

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

fn ask(
    reason: impl Into<String>,
    suggested_prefix: Option<String>,
    category: RiskCategory,
    rule_layer: RuleLayer,
    rule_id: impl Into<String>,
) -> PermissionVerdict {
    PermissionVerdict::Ask {
        reason: reason.into(),
        suggested_prefix,
        category,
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
        _ => "GRD-030",
    }
}

pub fn is_inline_arbitrary_code_command(command: &str) -> bool {
    for segment in extract_effective_command_segments(command) {
        let tokens = tokenize_shell_segment(&segment);
        let Some((head, args)) = strip_command_wrappers(&tokens) else {
            continue;
        };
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
            _ => false,
        };
        if is_inline {
            return true;
        }
    }
    false
}

fn is_path_outside_workspace(raw_candidate: &str, workspace_root: &Path) -> bool {
    let clean = raw_candidate
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | ',' | ';' | ')' | '(' | ']' | '['));
    if clean.is_empty()
        || matches!(
            clean,
            "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/stdin" | "/dev/zero"
        )
        || clean.starts_with("http://")
        || clean.starts_with("https://")
    {
        return false;
    }
    if clean == "~"
        || clean.starts_with("~/")
        || clean.starts_with("~\\")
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
        if candidate_path.starts_with(&canon_root)
            || std::fs::canonicalize(&candidate_path).is_ok_and(|ct| ct.starts_with(&canon_root))
        {
            return false;
        }
    }
    true
}

pub fn command_targets_outside_workspace(command: &str, workspace_root: &Path) -> bool {
    let bytes = command.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'>' {
            let mut j = i + 1 + usize::from(bytes.get(i + 1) == Some(&b'>'));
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
    for segment in extract_effective_command_segments(command) {
        for tok in tokenize_shell_segment(&segment).iter().skip(1) {
            let candidate = tok.split_once('=').map_or(tok.as_str(), |(_, val)| val);
            if is_path_outside_workspace(candidate, workspace_root) {
                return true;
            }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeCapability {
    FileWrite,
    GitCommit,
    ComputerInput,
}

impl ModeCapability {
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

pub fn mode_allows(mode: PermissionMode, capability: ModeCapability) -> bool {
    !matches!(mode, PermissionMode::Plan)
        || !matches!(
            capability,
            ModeCapability::FileWrite | ModeCapability::GitCommit | ModeCapability::ComputerInput
        )
}

pub fn require_mode_capability(mode: PermissionMode, capability: ModeCapability) -> AppResult<()> {
    if mode_allows(mode, capability) {
        return Ok(());
    }
    let (code, message, _) = capability.plan_denial();
    Err(AppError::coded(code, ErrorClass::UserFixable, message))
}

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
        return ask(
            format!(
                "Collaborate mode requires confirmation before writing '{}'",
                path.display()
            ),
            None,
            RiskCategory::DeleteData,
            RuleLayer::Default,
            RULE_COLLABORATE_WRITE,
        );
    }
    PermissionVerdict::Allow
}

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
                return match (code, ctx.mode) {
                    ("GRD-030", PermissionMode::Plan) => deny(
                        "GRD-030",
                        format!("Plan mode denies write outside workspace: {}", path.display()),
                        RuleLayer::Fixed,
                        RULE_OUTSIDE_WORKSPACE_WRITE,
                    ),
                    ("GRD-030", PermissionMode::Collaborate) => ask(
                        format!("Write target '{}' is outside the bound workspace and requires explicit confirmation.", path.display()),
                        None,
                        RiskCategory::DeleteData,
                        RuleLayer::Fixed,
                        RULE_OUTSIDE_WORKSPACE_WRITE,
                    ),
                    ("GRD-030", PermissionMode::Yolo) => deny(
                        "GRD-030",
                        format!("YOLO mode strictly denies writes outside the bound workspace: {}", path.display()),
                        RuleLayer::Fixed,
                        RULE_YOLO_OUTSIDE_WORKSPACE_DENY,
                    ),
                    ("GRD-031", PermissionMode::Collaborate | PermissionMode::Yolo) => ask(
                        err.to_string(),
                        None,
                        RiskCategory::ExternalSubmit,
                        RuleLayer::Fixed,
                        "fixed.path_sandbox",
                    ),
                    _ => deny(code, err.to_string(), RuleLayer::Fixed, "fixed.path_sandbox"),
                };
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
            if let Some(violation) = check_fixed_command_baseline(trimmed) {
                return match ctx.mode {
                    PermissionMode::Plan => deny("GRD-033", violation.reason, RuleLayer::Fixed, violation.rule_id),
                    PermissionMode::Yolo if targets_outside && violation.category == RiskCategory::DeleteData => deny(
                        "GRD-030",
                        format!("YOLO mode strictly denies destructive operations targeting paths outside the bound workspace: {trimmed}"),
                        RuleLayer::Fixed,
                        RULE_YOLO_OUTSIDE_WORKSPACE_DENY,
                    ),
                    PermissionMode::Collaborate | PermissionMode::Yolo => ask(
                        violation.reason,
                        None,
                        violation.category,
                        RuleLayer::Fixed,
                        violation.rule_id,
                    ),
                };
            }
            if is_read_only_inspection_command(trimmed) {
                return PermissionVerdict::Allow;
            }
            if targets_outside {
                return match ctx.mode {
                    PermissionMode::Plan => deny(
                        "PRM-012",
                        format!("Plan mode is read-only and blocks commands targeting outside workspace: {trimmed}"),
                        RuleLayer::Fixed,
                        RULE_OUTSIDE_WORKSPACE_WRITE,
                    ),
                    PermissionMode::Collaborate => ask(
                        format!("Command targets a path outside the bound workspace and requires confirmation: {trimmed}"),
                        None,
                        RiskCategory::DeleteData,
                        RuleLayer::Fixed,
                        RULE_OUTSIDE_WORKSPACE_WRITE,
                    ),
                    PermissionMode::Yolo => deny(
                        "GRD-030",
                        format!("YOLO mode strictly denies commands targeting paths outside the bound workspace: {trimmed}"),
                        RuleLayer::Fixed,
                        RULE_YOLO_OUTSIDE_WORKSPACE_DENY,
                    ),
                };
            }
            if is_inline_arbitrary_code_command(trimmed) {
                return match ctx.mode {
                    PermissionMode::Plan => deny(
                        "PRM-012",
                        format!("Plan mode is read-only and blocks inline code execution: {trimmed}"),
                        RuleLayer::Default,
                        RULE_PLAN_READONLY_CMD,
                    ),
                    PermissionMode::Collaborate => ask(
                        format!("Collaborate mode requires confirmation before executing inline code: {trimmed}"),
                        None,
                        RiskCategory::HighRiskSsh,
                        RuleLayer::Default,
                        RULE_ARBITRARY_CODE,
                    ),
                    PermissionMode::Yolo => PermissionVerdict::Allow,
                };
            }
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
                        ask(
                            format!("Collaborate mode requires confirmation before executing: {trimmed}"),
                            suggest_command_prefix(trimmed),
                            RiskCategory::HighRiskSsh,
                            RuleLayer::Default,
                            RULE_COMMAND_CONFIRM,
                        )
                    }
                }
                PermissionMode::Yolo => PermissionVerdict::Allow,
            }
        }
        M5Action::Subsystem(sub) => match (sub, ctx.mode) {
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
            _ => PermissionVerdict::Allow,
        },
    }
}

#[cfg(test)]
#[path = "mode_policy_tests.rs"]
mod tests;
