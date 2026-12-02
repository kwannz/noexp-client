//! Hook configuration loading, SHA-256 trust-boundary verification, and glob/tool matching
//! for `crates/core/src/run/hooks.rs` (Layer 2).

use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::guard::resolve_sandboxed_path;
use crate::tools::workspace_search::compile_glob_regex;
use kernel::{sha256_hex, AppError, AppResult, ErrorClass, Store};

pub(crate) const WORKSPACE_HOOKS_REL_PATH: &str = ".noexp/hooks.json";
pub const MAX_HOOK_TIMEOUT_SECS: u32 = 60;
pub const DEFAULT_HOOK_TIMEOUT_SECS: u32 = 30;
const MAX_HOOK_CONFIG_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HookEventKind {
    PreTool,
    PostEdit,
    PostTurn,
    PreCommit,
}

impl HookEventKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::PreTool => "pre_tool",
            Self::PostEdit => "post_edit",
            Self::PostTurn => "post_turn",
            Self::PreCommit => "pre_commit",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pre_tool" | "pretool" => Some(Self::PreTool),
            "post_edit" | "postedit" => Some(Self::PostEdit),
            "post_turn" | "postturn" => Some(Self::PostTurn),
            "pre_commit" | "precommit" => Some(Self::PreCommit),
            _unknown => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedHook {
    pub(crate) source: &'static str,
    pub(crate) event: HookEventKind,
    pub(crate) command: String,
    pub(crate) glob: Option<String>,
    pub(crate) tools: Vec<String>,
    pub(crate) timeout_secs: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct WorkspaceHookFile {
    pub(crate) sha256: String,
    pub(crate) approved: bool,
    pub(crate) hooks: Vec<ParsedHook>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHookEntry {
    #[serde(default)]
    event: Option<String>,
    command: String,
    #[serde(default)]
    glob: Option<String>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default, alias = "timeout_secs")]
    timeout_secs: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHooksFile {
    #[serde(default)]
    hooks: Vec<RawHookEntry>,
    #[serde(default, alias = "pre_tool")]
    pre_tool: Vec<RawHookEntry>,
    #[serde(default, alias = "post_edit")]
    post_edit: Vec<RawHookEntry>,
    #[serde(default, alias = "post_turn")]
    post_turn: Vec<RawHookEntry>,
    #[serde(default, alias = "pre_commit")]
    pre_commit: Vec<RawHookEntry>,
}

pub(crate) fn canonical_workspace_key(workspace_root: &Path) -> String {
    let resolved =
        fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = match raw.strip_prefix(r"\\?\") {
        Some(rest) => rest,
        None => raw.as_ref(),
    };
    stripped.trim().to_string()
}

pub(crate) fn load_global_hooks(data_dir: &Path) -> AppResult<Vec<ParsedHook>> {
    let path = data_dir.join("hooks.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let meta = fs::metadata(&path).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!(
                "Failed to inspect global hooks.json '{}': {err}",
                path.display()
            ),
        )
    })?;
    if meta.len() > MAX_HOOK_CONFIG_BYTES {
        return Err(AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Global hooks.json exceeds size limit ({MAX_HOOK_CONFIG_BYTES} bytes)"),
        ));
    }
    let raw_bytes = fs::read(&path).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!(
                "Failed to read global hooks.json '{}': {err}",
                path.display()
            ),
        )
    })?;
    parse_hooks_bytes(&raw_bytes, "global")
}

pub(crate) fn load_workspace_hooks(
    store: &dyn Store,
    workspace_root: &Path,
) -> AppResult<Option<WorkspaceHookFile>> {
    let raw_rel = Path::new(WORKSPACE_HOOKS_REL_PATH);
    let candidate = workspace_root.join(raw_rel);
    if !candidate.exists() && fs::symlink_metadata(&candidate).is_err() {
        return Ok(None);
    }
    let resolved = resolve_sandboxed_path(workspace_root, raw_rel, false)?;
    let meta = fs::metadata(&resolved).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Failed to inspect {WORKSPACE_HOOKS_REL_PATH}: {err}"),
        )
    })?;
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_HOOK_CONFIG_BYTES {
        return Err(AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!(
                "{WORKSPACE_HOOKS_REL_PATH} exceeds size limit ({MAX_HOOK_CONFIG_BYTES} bytes)"
            ),
        ));
    }
    let raw_bytes = fs::read(&resolved).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Failed to read {WORKSPACE_HOOKS_REL_PATH}: {err}"),
        )
    })?;
    let sha256 = sha256_hex(&raw_bytes);
    let hooks = parse_hooks_bytes(&raw_bytes, "workspace")?;
    let key = canonical_workspace_key(workspace_root);
    let approved = store.get_hook_approval(&key)?.as_deref() == Some(sha256.as_str());
    Ok(Some(WorkspaceHookFile {
        sha256,
        approved,
        hooks,
    }))
}

fn parse_hooks_bytes(raw_bytes: &[u8], source: &'static str) -> AppResult<Vec<ParsedHook>> {
    let text = std::str::from_utf8(raw_bytes).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Invalid UTF-8 in {source} hooks.json: {err}"),
        )
    })?;
    let parsed: RawHooksFile = serde_json::from_str(text).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Invalid JSON in {source} hooks.json: {err}"),
        )
    })?;

    let mut out = Vec::new();
    for entry in parsed.hooks {
        let Some(ev_name) = entry.event.as_deref() else {
            return Err(AppError::coded(
                "HOK-004",
                ErrorClass::UserFixable,
                format!("Hook entry in {source} hooks.json is missing required 'event' field"),
            ));
        };
        let Some(event) = HookEventKind::parse(ev_name) else {
            return Err(AppError::coded(
                "HOK-004",
                ErrorClass::UserFixable,
                format!("Unsupported hook event '{ev_name}' in {source} hooks.json"),
            ));
        };
        out.push(normalize_hook_entry(entry, event, source)?);
    }
    for (event, entries) in [
        (HookEventKind::PreTool, parsed.pre_tool),
        (HookEventKind::PostEdit, parsed.post_edit),
        (HookEventKind::PostTurn, parsed.post_turn),
        (HookEventKind::PreCommit, parsed.pre_commit),
    ] {
        for entry in entries {
            out.push(normalize_hook_entry(entry, event, source)?);
        }
    }
    Ok(out)
}

fn normalize_hook_entry(
    entry: RawHookEntry,
    event: HookEventKind,
    source: &'static str,
) -> AppResult<ParsedHook> {
    let command = entry.command.trim().to_string();
    if command.is_empty() {
        return Err(AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Hook command in {source} hooks.json cannot be empty"),
        ));
    }
    let glob = entry
        .glob
        .map(|g| g.trim().to_string())
        .filter(|g| !g.is_empty());
    let tools = entry
        .tools
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let timeout_secs = match entry.timeout_secs {
        Some(secs) => secs,
        None => DEFAULT_HOOK_TIMEOUT_SECS,
    }
    .clamp(1, MAX_HOOK_TIMEOUT_SECS);
    Ok(ParsedHook {
        source,
        event,
        command,
        glob,
        tools,
        timeout_secs,
    })
}

pub(crate) fn hook_matches_pre_tool(hook: &ParsedHook, tool_name: &str) -> bool {
    if hook.tools.is_empty() {
        matches!(
            tool_name,
            "workspace_edit_file" | "workspace_write_file" | "workspace_terminal_exec"
        )
    } else {
        hook.tools.iter().any(|t| t == tool_name || t == "*")
    }
}

pub(crate) fn hook_matches_post_edit_glob(hook: &ParsedHook, norm_rel_path: &str) -> bool {
    let Some(ref raw_glob) = hook.glob else {
        return true;
    };
    let Ok(re) = compile_glob_regex(raw_glob) else {
        return false;
    };
    if !raw_glob.contains('/') && !raw_glob.contains('\\') {
        let basename = match Path::new(norm_rel_path)
            .file_name()
            .and_then(|n| n.to_str())
        {
            Some(name) => name,
            None => norm_rel_path,
        };
        re.is_match(basename) || re.is_match(norm_rel_path)
    } else {
        re.is_match(norm_rel_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_commit_hook_is_parsed_and_retained() {
        let json = br#"{"hooks":[{"event":"pre_commit","command":"echo check"}]}"#;
        let parsed = parse_hooks_bytes(json, "global").expect("parse hooks");
        assert_eq!(
            parsed.len(),
            1,
            "pre_commit hook must be parsed and retained"
        );
        assert_eq!(parsed[0].event.as_str(), "pre_commit");
        assert_eq!(parsed[0].command, "echo check");
    }
}
