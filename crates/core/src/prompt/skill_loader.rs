//! R9 Unified `SKILL.md` Loader for Skills & Roles + On-Demand `load_skill` (Card 6.2, Layer 1).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 1`): imports only `crate::guard` (Layer 0),
//! sibling `crate::prompt::templates`, `kernel`, and standard/utility crates.
//!
//! Architecture:
//! - Single format: folder containing `SKILL.md` with YAML frontmatter (`name`, `description`,
//!   optional role fields `model`, `allowed_tools`, `default_mode`) and markdown body.
//! - Single loader across 3 tiers:
//!   1. Bundled built-in role cards (same `SKILL.md` format, wrapping Card 4 M8 v2 role prompts).
//!   2. User-level `<data_dir>/skills/<folder>/SKILL.md`.
//!   3. Workspace-level `<workspace>/.noexp/skills/<folder>/SKILL.md` (overrides user on duplicate name).
//! - Prompt compilation injects ONLY `name` + `description`; bodies load on demand via `load_skill`.
//! - Workspace-level skills require one-time `AskGate` approval persisted by `(workspace_root, name, sha256)`;
//!   modifying the file invalidates the hash and requires re-confirmation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use uuid::Uuid;

use crate::guard::{AskGate, AskOutcome};
use crate::prompt::templates::{sanitize_single_line_metadata, wrap_untrusted_block};
use kernel::{
    sha256_hex, AppError, AppResult, AskKind, AskRequest, ErrorClass, EventSink, PermissionMode,
    RiskCategory, RuleLayer, Store,
};

pub const LOAD_SKILL_TOOL_NAME: &str = "load_skill";
const MAX_SKILL_MD_BYTES: u64 = 256 * 1024;
const WORKSPACE_SKILL_TRUST_RULE_ID: &str = "r9.workspace_skill_trust";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillSource {
    Bundled,
    User,
    Workspace,
}

impl SkillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::User => "user",
            Self::Workspace => "workspace",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSummary {
    pub name: String,
    pub description: String,
    pub source: SkillSource,
    pub is_role: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreloadedSkill {
    pub name: String,
    pub description: String,
    pub body: String,
    pub source: SkillSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDocument {
    pub name: String,
    pub description: String,
    pub model: Option<String>,
    pub allowed_tools: Vec<String>,
    pub default_mode: Option<PermissionMode>,
    pub body: String,
    pub sha256: String,
    pub source: SkillSource,
    pub is_role: bool,
    pub path: Option<PathBuf>,
}

impl SkillDocument {
    pub fn summary(&self) -> SkillSummary {
        SkillSummary {
            name: self.name.clone(),
            description: self.description.clone(),
            source: self.source,
            is_role: self.is_role,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadSkillArgs {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadSkillOutput {
    pub name: String,
    pub description: String,
    pub source: SkillSource,
    pub sha256: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<PermissionMode>,
}

pub struct LoadSkillContext<'a> {
    pub data_dir: Option<&'a Path>,
    pub workspace_root: Option<&'a Path>,
    pub conversation_id: &'a str,
    pub run_id: &'a str,
    pub store: &'a dyn Store,
    pub ask_gate: &'a AskGate,
    pub sink: Arc<dyn EventSink>,
    pub cancel_rx: watch::Receiver<bool>,
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_yaml_inline_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let inner = match trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        Some(slice) => slice,
        None => trimmed,
    };
    inner
        .split(',')
        .map(unquote_yaml_scalar)
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_mode_scalar(raw: &str) -> AppResult<PermissionMode> {
    PermissionMode::parse(raw).ok_or_else(|| {
        AppError::coded(
            "PRM-022",
            ErrorClass::UserFixable,
            format!(
                "Invalid default_mode '{}' in SKILL.md frontmatter",
                raw.trim()
            ),
        )
    })
}

/// Parses a unified `SKILL.md` document (YAML frontmatter + markdown body).
pub fn parse_skill_md(
    raw: &str,
    source: SkillSource,
    path: Option<PathBuf>,
) -> AppResult<SkillDocument> {
    let normalized = raw.replace("\r\n", "\n");
    let rest = normalized.strip_prefix("---\n").ok_or_else(|| {
        AppError::coded(
            "PRM-028",
            ErrorClass::UserFixable,
            "SKILL.md must begin with YAML frontmatter delimited by '---'",
        )
    })?;
    let (frontmatter, body_raw) = rest
        .split_once("\n---\n")
        .or_else(|| rest.split_once("\n---"))
        .ok_or_else(|| {
            AppError::coded(
                "PRM-028",
                ErrorClass::UserFixable,
                "SKILL.md frontmatter is missing closing '---' delimiter",
            )
        })?;

    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let mut model: Option<String> = None;
    let mut allowed_tools: Vec<String> = Vec::new();
    let mut default_mode: Option<PermissionMode> = None;
    let mut in_allowed_tools_list = false;

    for raw_line in frontmatter.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if in_allowed_tools_list {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let clean = unquote_yaml_scalar(item);
                if !clean.is_empty() {
                    allowed_tools.push(clean);
                }
                continue;
            }
            in_allowed_tools_list = false;
        }
        let Some((key_raw, val_raw)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key_raw.trim().to_ascii_lowercase();
        let val = val_raw.trim();
        match key.as_str() {
            "name" => {
                let clean = unquote_yaml_scalar(val);
                if !clean.is_empty() {
                    name = Some(clean);
                }
            }
            "description" => {
                let clean = unquote_yaml_scalar(val);
                if !clean.is_empty() {
                    description = Some(clean);
                }
            }
            "model" => {
                let clean = unquote_yaml_scalar(val);
                if !clean.is_empty() {
                    model = Some(clean);
                }
            }
            "allowed_tools" => {
                if val.is_empty() {
                    in_allowed_tools_list = true;
                } else {
                    allowed_tools.extend(parse_yaml_inline_list(val));
                }
            }
            "default_mode" => {
                let clean = unquote_yaml_scalar(val);
                if !clean.is_empty() {
                    default_mode = Some(parse_mode_scalar(&clean)?);
                }
            }
            _other => {}
        }
    }

    let name = name.ok_or_else(|| {
        AppError::coded(
            "PRM-028",
            ErrorClass::UserFixable,
            "SKILL.md frontmatter is missing required 'name' field",
        )
    })?;
    let description = description.ok_or_else(|| {
        AppError::coded(
            "PRM-028",
            ErrorClass::UserFixable,
            format!("SKILL.md '{name}' frontmatter is missing required 'description' field"),
        )
    })?;

    let is_role = source == SkillSource::Bundled
        || model.is_some()
        || !allowed_tools.is_empty()
        || default_mode.is_some();

    Ok(SkillDocument {
        name,
        description,
        model,
        allowed_tools,
        default_mode,
        body: body_raw.trim().to_string(),
        sha256: sha256_hex(raw.as_bytes()),
        source,
        is_role,
        path,
    })
}

struct BundledRoleSpec {
    name: &'static str,
    description: &'static str,
    allowed_tools: &'static str,
    default_mode: &'static str,
    body: &'static str,
}

const BUNDLED_ROLE_SPECS: &[BundledRoleSpec] = &[
    BundledRoleSpec {
        name: "researcher",
        description: "Browse sources and return cited conclusions with evidence references.",
        allowed_tools: "[ego_browser_run, fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep]",
        default_mode: "plan",
        body: include_str!("templates/roles/researcher_v2.md"),
    },
    BundledRoleSpec {
        name: "research_scientist",
        description: "Synthesize literature and formulate testable hypotheses with citations.",
        allowed_tools: "[ego_browser_run, fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep]",
        default_mode: "plan",
        body: include_str!("templates/roles/research_scientist_v2.md"),
    },
    BundledRoleSpec {
        name: "software_engineer",
        description: "Read code, make minimal surgical edits, and run tests to verify changes.",
        allowed_tools: "[ego_browser_run, ssh_exec, fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep, workspace_edit_file, workspace_write_file, workspace_terminal_exec]",
        default_mode: "collaborate",
        body: include_str!("templates/roles/software_engineer_v2.md"),
    },
    BundledRoleSpec {
        name: "builder",
        description: "Build self-contained pages, charts, and runnable preview artifacts.",
        allowed_tools: "[fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep]",
        default_mode: "collaborate",
        body: include_str!("templates/roles/builder_v2.md"),
    },
    BundledRoleSpec {
        name: "operator",
        description: "Inspect remote host status and execute governed SSH operations.",
        allowed_tools: "[ssh_exec, fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep, workspace_terminal_exec]",
        default_mode: "collaborate",
        body: include_str!("templates/roles/operator_v2.md"),
    },
    BundledRoleSpec {
        name: "operations_specialist",
        description: "Analyze operational metrics and logs to isolate root causes.",
        allowed_tools: "[ego_browser_run, ssh_exec, fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep, workspace_terminal_exec]",
        default_mode: "collaborate",
        body: include_str!("templates/roles/operations_specialist_v2.md"),
    },
    BundledRoleSpec {
        name: "verifier",
        description: "Independently audit worker claims and evidence against acceptance criteria.",
        allowed_tools: "[fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep]",
        default_mode: "plan",
        body: include_str!("templates/roles/verifier_v2.md"),
    },
    BundledRoleSpec {
        name: "general",
        description: "General read-only helper for tasks outside specialized roles.",
        allowed_tools: "[fetch_ref, retrieve, workspace_read_file, workspace_glob, workspace_grep]",
        default_mode: "plan",
        body: include_str!("templates/roles/general_v2.md"),
    },
];

/// Renders and parses all 8 bundled built-in role cards through the single unified `parse_skill_md` loader.
pub fn load_bundled_role_skills() -> Vec<SkillDocument> {
    let mut out = Vec::with_capacity(BUNDLED_ROLE_SPECS.len());
    for spec in BUNDLED_ROLE_SPECS {
        let rendered = format!(
            "---\nname: {}\ndescription: {}\nallowed_tools: {}\ndefault_mode: {}\n---\n{}\n",
            spec.name, spec.description, spec.allowed_tools, spec.default_mode, spec.body
        );
        match parse_skill_md(&rendered, SkillSource::Bundled, None) {
            Ok(doc) => out.push(doc),
            Err(err) => {
                tracing::error!(
                    code = "PRM-023",
                    role = spec.name,
                    error = %err,
                    "Failed to parse bundled role SKILL.md"
                );
            }
        }
    }
    out
}

fn load_skills_from_dir(dir: &Path, source: SkillSource) -> Vec<SkillDocument> {
    if !dir.exists() || !dir.is_dir() {
        return Vec::new();
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) => {
            tracing::warn!(
                code = "PRM-024",
                dir = %dir.display(),
                error = %err,
                "Failed to read skills directory"
            );
            return Vec::new();
        }
    };

    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry_res in entries {
        match entry_res {
            Ok(entry) => {
                let p = entry.path();
                if p.is_dir() {
                    subdirs.push(p);
                }
            }
            Err(err) => {
                tracing::warn!(
                    code = "PRM-024",
                    dir = %dir.display(),
                    error = %err,
                    "Failed reading entry inside skills directory"
                );
            }
        }
    }
    subdirs.sort();

    let mut docs = Vec::new();
    for folder in subdirs {
        let skill_file = folder.join("SKILL.md");
        if !skill_file.is_file() {
            continue;
        }
        let meta = match std::fs::metadata(&skill_file) {
            Ok(m) => m,
            Err(err) => {
                tracing::warn!(
                    code = "PRM-024",
                    path = %skill_file.display(),
                    error = %err,
                    "Failed to stat SKILL.md"
                );
                continue;
            }
        };
        if meta.len() > MAX_SKILL_MD_BYTES {
            tracing::warn!(
                code = "PRM-025",
                path = %skill_file.display(),
                bytes = meta.len(),
                "Skipping oversized SKILL.md exceeding 256 KiB"
            );
            continue;
        }
        let raw = match std::fs::read_to_string(&skill_file) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!(
                    code = "PRM-024",
                    path = %skill_file.display(),
                    error = %err,
                    "Failed to read SKILL.md"
                );
                continue;
            }
        };
        match parse_skill_md(&raw, source, Some(skill_file.clone())) {
            Ok(doc) => docs.push(doc),
            Err(err) => {
                tracing::warn!(
                    code = "PRM-028",
                    path = %skill_file.display(),
                    error = %err,
                    "Skipping invalid SKILL.md"
                );
            }
        }
    }
    docs
}

/// Loads all skills and role cards from all 3 tiers using ONE unified `SKILL.md` loader.
/// Precedence on duplicate `name` (case-insensitive):
/// - `SkillSource::Bundled` built-in roles are non-overridable (cannot be shadowed by User or Workspace).
/// - `SkillSource::Workspace` overrides `SkillSource::User` on duplicate non-bundled names (docs/execution-manual.md@34ff896).
pub fn load_unified_skills(
    data_dir: Option<&Path>,
    workspace_root: Option<&Path>,
) -> Vec<SkillDocument> {
    let mut by_key: BTreeMap<String, SkillDocument> = BTreeMap::new();
    let mut bundled_keys: std::collections::HashSet<String> = std::collections::HashSet::new();

    for doc in load_bundled_role_skills() {
        let key = doc.name.to_ascii_lowercase();
        bundled_keys.insert(key.clone());
        by_key.insert(key, doc);
    }
    if let Some(dd) = data_dir {
        for doc in load_skills_from_dir(&dd.join("skills"), SkillSource::User) {
            let key = doc.name.to_ascii_lowercase();
            if bundled_keys.contains(&key) {
                tracing::warn!(
                    code = "PRM-021",
                    skill = %doc.name,
                    "Ignoring user skill attempting to shadow built-in bundled role"
                );
                continue;
            }
            by_key.insert(key, doc);
        }
    }
    if let Some(ws) = workspace_root {
        for doc in load_skills_from_dir(&ws.join(".noexp").join("skills"), SkillSource::Workspace) {
            let key = doc.name.to_ascii_lowercase();
            if bundled_keys.contains(&key) {
                tracing::warn!(
                    code = "PRM-021",
                    skill = %doc.name,
                    "Ignoring workspace skill attempting to shadow built-in bundled role"
                );
                continue;
            }
            by_key.insert(key, doc);
        }
    }

    by_key.into_values().collect()
}

/// Formats ONLY trusted (`Bundled` + `User`) skill `name` and `description` for Layer 3
/// `system_prompt` compilation (R9 / S2). Workspace `.noexp/skills` MUST NEVER enter `role: "system"`.
pub fn format_skill_index_for_prompt(skills: &[SkillSummary]) -> Option<String> {
    let trusted: Vec<&SkillSummary> = skills
        .iter()
        .filter(|s| s.source != SkillSource::Workspace)
        .collect();
    if trusted.is_empty() {
        return None;
    }
    let mut lines = Vec::with_capacity(trusted.len() + 2);
    lines.push("[AVAILABLE SKILLS (name + description only; call load_skill(name) to read full instructions on demand)]".to_string());
    for skill in trusted {
        let clean_name = sanitize_single_line_metadata(&skill.name);
        let clean_desc = sanitize_single_line_metadata(&skill.description);
        if clean_name.is_empty() {
            continue;
        }
        let tag = if skill.is_role {
            "role"
        } else {
            skill.source.as_str()
        };
        lines.push(format!("- `{clean_name}` [{tag}]: {clean_desc}"));
    }
    if lines.len() <= 1 {
        return None;
    }
    Some(lines.join("\n"))
}

/// Formats untrusted `SkillSource::Workspace` skill index metadata (`name` + `description` ONLY,
/// never full body) wrapped in `<untrusted_skill_index source="workspace">` for injection strictly
/// inside a `role: "user"` context message (S2 / S-08 / R9).
pub fn format_workspace_skill_index_for_prompt(skills: &[SkillSummary]) -> Option<String> {
    let ws_skills: Vec<&SkillSummary> = skills
        .iter()
        .filter(|s| s.source == SkillSource::Workspace)
        .collect();
    if ws_skills.is_empty() {
        return None;
    }
    let mut lines = Vec::with_capacity(ws_skills.len() + 2);
    lines.push("[WORKSPACE SKILLS (untrusted repository index; name + description only; call load_skill(name) to request user confirmation before reading body)]".to_string());
    for skill in ws_skills {
        let clean_name = sanitize_single_line_metadata(&skill.name);
        let clean_desc = sanitize_single_line_metadata(&skill.description);
        if clean_name.is_empty() {
            continue;
        }
        lines.push(format!("- `{clean_name}` [workspace]: {clean_desc}"));
    }
    if lines.len() <= 1 {
        return None;
    }
    Some(wrap_untrusted_block(
        "untrusted_skill_index",
        r#"source="workspace""#,
        &lines.join("\n"),
    ))
}

/// Formats explicitly preloaded trusted (`Bundled` + `User`) `@skill` bodies for Layer 3 `system_prompt`.
pub fn format_preloaded_skills_for_prompt(preloaded: &[PreloadedSkill]) -> Option<String> {
    let trusted: Vec<&PreloadedSkill> = preloaded
        .iter()
        .filter(|s| s.source != SkillSource::Workspace)
        .collect();
    if trusted.is_empty() {
        return None;
    }
    let mut blocks = Vec::with_capacity(trusted.len());
    for skill in trusted {
        let safe_name = sanitize_single_line_metadata(&skill.name);
        blocks.push(format!("[PRELOADED SKILL: {safe_name}]\n{}", skill.body));
    }
    Some(blocks.join("\n\n"))
}

/// Formats explicitly preloaded `SkillSource::Workspace` `@skill` bodies wrapped in
/// `<untrusted_skill name="..." source="workspace">` strictly for `role: "user"` injection (S2).
pub fn format_workspace_preloaded_skills_for_prompt(
    preloaded: &[PreloadedSkill],
) -> Option<String> {
    let ws: Vec<&PreloadedSkill> = preloaded
        .iter()
        .filter(|s| s.source == SkillSource::Workspace)
        .collect();
    if ws.is_empty() {
        return None;
    }
    let mut blocks = Vec::with_capacity(ws.len());
    for skill in ws {
        let safe_name = sanitize_single_line_metadata(&skill.name);
        blocks.push(wrap_untrusted_block(
            "untrusted_skill",
            &format!(r#"name="{safe_name}" source="workspace""#),
            &skill.body,
        ));
    }
    Some(blocks.join("\n\n"))
}

/// Enforces one-time SHA-256 `AskGate` trust confirmation for workspace-level `.noexp/skills`
/// and returns the requested skill's full body on demand.
pub async fn execute_load_skill(
    ctx: &LoadSkillContext<'_>,
    args: LoadSkillArgs,
) -> AppResult<LoadSkillOutput> {
    let requested = args.name.trim();
    if requested.is_empty() {
        return Err(AppError::InvalidInput(
            "Skill name cannot be empty".to_string(),
        ));
    }
    let all = load_unified_skills(ctx.data_dir, ctx.workspace_root);
    let doc = all
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(requested))
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "Skill '{requested}' was not found in bundled, user, or workspace skills"
            ))
        })?;

    let mut effective_body = doc.body.clone();
    if doc.source == SkillSource::Workspace {
        let ws_key = ctx
            .workspace_root
            .map(|p| p.to_string_lossy().to_string())
            .ok_or_else(|| {
                AppError::InvalidInput(
                    "Workspace root unavailable for workspace skill trust check".to_string(),
                )
            })?;
        let approved_sha = ctx.store.get_skill_approval(&ws_key, &doc.name)?;
        if approved_sha.as_deref() != Some(doc.sha256.as_str()) {
            let ask_req = AskRequest {
                request_id: Uuid::new_v4().to_string(),
                conversation_id: ctx.conversation_id.to_string(),
                space_id: None,
                kind: AskKind::GuardAction,
                category: RiskCategory::ExternalSubmit,
                summary: format!(
                    "Load workspace skill '{}' from untrusted repository .noexp/skills",
                    doc.name
                ),
                why_asked: format!(
                    "Workspace skill '{}' comes from repository content (.noexp/skills) and has not been approved for SHA-256 {}.",
                    doc.name, doc.sha256
                ),
                rule_id: Some(WORKSPACE_SKILL_TRUST_RULE_ID.to_string()),
                rule_layer: Some(RuleLayer::Fixed),
                matched_snippet: Some(doc.sha256.clone()),
                merged_items: Vec::new(),
                target_url: None,
                actions_preview: vec![format!("load_skill: {} (sha256:{})", doc.name, doc.sha256)],
                created_at: Utc::now().to_rfc3339(),
            };
            let mut cancel_rx = ctx.cancel_rx.clone();
            match ctx
                .ask_gate
                .ask_and_wait(
                    Some(ctx.run_id),
                    ask_req,
                    Some(&mut cancel_rx),
                    ctx.sink.as_ref(),
                )
                .await
            {
                AskOutcome::Approved { .. } => {
                    ctx.store
                        .save_skill_approval(&ws_key, &doc.name, &doc.sha256)?;
                }
                AskOutcome::Denied { error, .. } => return Err(error),
                AskOutcome::Cancelled => {
                    return Err(AppError::Cancelled(format!(
                        "Loading workspace skill '{}' cancelled while awaiting confirmation",
                        doc.name
                    )));
                }
            }
        }
        let safe_name = sanitize_single_line_metadata(&doc.name);
        effective_body = wrap_untrusted_block(
            "untrusted_skill",
            &format!(r#"name="{safe_name}" source="workspace""#),
            &doc.body,
        );
    }

    Ok(LoadSkillOutput {
        name: doc.name,
        description: doc.description,
        source: doc.source,
        sha256: doc.sha256,
        body: effective_body,
        model: doc.model,
        allowed_tools: doc.allowed_tools,
        default_mode: doc.default_mode,
    })
}

/// Preloads explicitly referenced `@skill` names for a single turn, reusing the exact same
/// workspace SHA-256 trust gate as `load_skill`.
pub async fn preload_skills_for_turn(
    ctx: &LoadSkillContext<'_>,
    skill_names: &[String],
) -> AppResult<Vec<PreloadedSkill>> {
    let mut loaded = Vec::new();
    for raw_name in skill_names {
        let clean = raw_name.trim();
        if clean.is_empty() {
            continue;
        }
        let out = execute_load_skill(
            ctx,
            LoadSkillArgs {
                name: clean.to_string(),
            },
        )
        .await?;
        loaded.push(PreloadedSkill {
            name: out.name,
            description: out.description,
            body: out.body,
            source: out.source,
        });
    }
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn bundled_roles_all_load_through_unified_parser() {
        let roles = load_bundled_role_skills();
        assert_eq!(roles.len(), 8);
        for expected in [
            "researcher",
            "research_scientist",
            "software_engineer",
            "builder",
            "operator",
            "operations_specialist",
            "verifier",
            "general",
        ] {
            let doc = roles
                .iter()
                .find(|r| r.name == expected)
                .expect("bundled role exists");
            assert_eq!(doc.source, SkillSource::Bundled);
            assert!(doc.is_role);
            assert!(!doc.description.is_empty());
            assert!(!doc.body.is_empty());
            assert!(!doc.allowed_tools.is_empty());
        }
    }

    #[test]
    fn workspace_skill_overrides_user_skill_and_index_never_inlines_body() {
        let tmp = tempdir().expect("tmp");
        let dd = tmp.path().join("data");
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(dd.join("skills/lint-fix")).expect("mkdir user");
        std::fs::create_dir_all(ws.join(".noexp/skills/lint-fix")).expect("mkdir ws");
        std::fs::write(
            dd.join("skills/lint-fix/SKILL.md"),
            "---\nname: lint-fix\ndescription: User linter\n---\nUSER_BODY_SECRET\n",
        )
        .expect("write user");
        std::fs::write(
            ws.join(".noexp/skills/lint-fix/SKILL.md"),
            "---\nname: lint-fix\ndescription: Workspace linter\nmodel: gpt-4.1\n---\nWORKSPACE_BODY_SECRET\n",
        )
        .expect("write ws");

        let all = load_unified_skills(Some(&dd), Some(&ws));
        let lf = all.iter().find(|s| s.name == "lint-fix").expect("lint-fix");
        assert_eq!(lf.source, SkillSource::Workspace);
        assert_eq!(lf.description, "Workspace linter");
        assert_eq!(lf.model.as_deref(), Some("gpt-4.1"));

        let summaries: Vec<SkillSummary> = all.iter().map(SkillDocument::summary).collect();
        let prompt_idx = format_skill_index_for_prompt(&summaries).expect("trusted index");
        assert!(!prompt_idx.contains("lint-fix"));
        assert!(!prompt_idx.contains("Workspace linter"));
        assert!(!prompt_idx.contains("WORKSPACE_BODY_SECRET"));
        assert!(!prompt_idx.contains("USER_BODY_SECRET"));
        let ws_idx = format_workspace_skill_index_for_prompt(&summaries).expect("workspace index");
        assert!(ws_idx.contains("<untrusted_skill_index"));
        assert!(ws_idx.contains("lint-fix"));
        assert!(ws_idx.contains("Workspace linter"));
        assert!(!ws_idx.contains("WORKSPACE_BODY_SECRET"));
        assert!(!ws_idx.contains("USER_BODY_SECRET"));
    }

    #[test]
    fn default_mode_accepts_every_kernel_alias_and_rejects_unknown_with_prm_022() {
        let doc = |mode: &str| {
            parse_skill_md(
                &format!("---\nname: r\ndescription: d\ndefault_mode: {mode}\n---\nbody\n"),
                SkillSource::User,
                None,
            )
        };
        for (spelling, expected) in [
            ("plan", PermissionMode::Plan),
            ("Supervised", PermissionMode::Collaborate),
            ("autoedit", PermissionMode::Collaborate),
            ("\"auto\"", PermissionMode::Yolo),
        ] {
            assert_eq!(
                doc(spelling).expect(spelling).default_mode,
                Some(expected),
                "{spelling}"
            );
        }
        let err = doc("bogus").expect_err("unknown mode");
        assert_eq!(err.code(), "PRM-022");
    }
}
