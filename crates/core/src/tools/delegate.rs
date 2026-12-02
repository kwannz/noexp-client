//! Multi-agent delegation contracts, built-in read-only role templates, argument validation,
//! and code-enforced evidence verification (Section 6.3, Layer 1).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER`): this module lives in `tools` (layer 1) and
//! NEVER imports `crate::run` or `crate::orchestrate`. Layer 3 (`orchestrate`) consumes these
//! contracts and drives child runs downward.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::specialist_roles::{
    OPERATIONS_SPECIALIST_PROFILE, RESEARCH_SCIENTIST_PROFILE, SOFTWARE_ENGINEER_PROFILE,
};
use crate::tools::registry::{
    EGO_BROWSER_RUN_TOOL_NAME, FETCH_REF_TOOL_NAME, RETRIEVE_TOOL_NAME, SSH_EXEC_TOOL_NAME,
    WORKSPACE_EDIT_TOOL_NAME, WORKSPACE_GLOB_TOOL_NAME, WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME, WORKSPACE_TERMINAL_TOOL_NAME, WORKSPACE_WRITE_TOOL_NAME,
};
use kernel::{AppError, AppResult, Store};

pub const ROLE_TEMPLATE_VERSION: &str = "v2";

pub const MAX_DELEGATE_TASK_CHARS: usize = 8_000;
pub const MAX_ACCEPTANCE_CRITERIA_CHARS: usize = 4_000;
pub const MIN_DELEGATE_TOOL_STEPS: u32 = 1;
pub const MAX_DELEGATE_TOOL_STEPS: u32 = 32;
pub const MIN_DELEGATE_DURATION_SECS: u64 = 5;
pub const MAX_DELEGATE_DURATION_SECS: u64 = 600;

pub const RESEARCHER_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/researcher_v2.md");
pub const OPERATOR_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/operator_v2.md");
pub const BUILDER_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/builder_v2.md");
pub const VERIFIER_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/verifier_v2.md");
pub const GENERAL_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/general_v2.md");

const VALID_EVIDENCE_PREFIXES: &[&str] = &[
    "ref_",
    "stored_",
    "artifact_",
    "art_",
    "out_",
    "mem_",
    "run_",
    "trace_",
    "msg_",
];

/// Tool allowlists for each built-in child role (M8 workspace tool role matrix + Section 6.3).
/// Notice none of the built-in child roles include `delegate` or `request_capability`,
/// preventing unbounded recursive fan-out and ensuring capability grants stay with the root run.
const RESEARCHER_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
];
const OPERATOR_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_TERMINAL_TOOL_NAME,
];
const BUILDER_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_EDIT_TOOL_NAME,
    WORKSPACE_WRITE_TOOL_NAME,
    WORKSPACE_TERMINAL_TOOL_NAME,
];
const VERIFIER_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
];
const GENERAL_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_EDIT_TOOL_NAME,
    WORKSPACE_WRITE_TOOL_NAME,
    WORKSPACE_TERMINAL_TOOL_NAME,
];

/// Execution budget limits for a delegated child run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RoleLimits {
    pub max_tool_steps: u32,
    pub max_duration_secs: u64,
}

/// Built-in read-only roles defined in Section 6.3 (5 core roles + 3 domain specialist roles:
/// Research Scientist / 科研, Software Engineer / 开发, Operations Specialist / 运营).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInRole {
    #[serde(alias = "调研")]
    Researcher,
    #[serde(alias = "操作")]
    Operator,
    #[serde(alias = "构建")]
    Builder,
    #[serde(alias = "验收")]
    Verifier,
    #[serde(alias = "通用")]
    General,
    #[serde(alias = "科研", alias = "research")]
    ResearchScientist,
    #[serde(alias = "开发", alias = "engineering", alias = "engineer")]
    SoftwareEngineer,
    #[serde(alias = "运营", alias = "operations", alias = "ops")]
    OperationsSpecialist,
}

impl BuiltInRole {
    pub const ALL: [BuiltInRole; 8] = [
        BuiltInRole::Researcher,
        BuiltInRole::Operator,
        BuiltInRole::Builder,
        BuiltInRole::Verifier,
        BuiltInRole::General,
        BuiltInRole::ResearchScientist,
        BuiltInRole::SoftwareEngineer,
        BuiltInRole::OperationsSpecialist,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            BuiltInRole::Researcher => "researcher",
            BuiltInRole::Operator => "operator",
            BuiltInRole::Builder => "builder",
            BuiltInRole::Verifier => "verifier",
            BuiltInRole::General => "general",
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.id,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.id,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.id,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            BuiltInRole::Researcher => "Researcher",
            BuiltInRole::Operator => "Operator",
            BuiltInRole::Builder => "Builder",
            BuiltInRole::Verifier => "Verifier",
            BuiltInRole::General => "General",
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.display_name,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.display_name,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.display_name,
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "researcher" | "调研" => Some(BuiltInRole::Researcher),
            "operator" | "操作" => Some(BuiltInRole::Operator),
            "builder" | "构建" => Some(BuiltInRole::Builder),
            "verifier" | "验收" => Some(BuiltInRole::Verifier),
            "general" | "通用" => Some(BuiltInRole::General),
            "research_scientist" | "research" | "科研" => Some(BuiltInRole::ResearchScientist),
            "software_engineer" | "engineering" | "engineer" | "开发" => {
                Some(BuiltInRole::SoftwareEngineer)
            }
            "operations_specialist" | "operations" | "ops" | "运营" => {
                Some(BuiltInRole::OperationsSpecialist)
            }
            _ => None,
        }
    }

    pub fn template_version(&self) -> &'static str {
        ROLE_TEMPLATE_VERSION
    }

    /// Returns the immutable compile-time versioned Layer 3 role template text.
    pub fn prompt_template(&self) -> &'static str {
        match self {
            BuiltInRole::Researcher => RESEARCHER_ROLE_TEMPLATE,
            BuiltInRole::Operator => OPERATOR_ROLE_TEMPLATE,
            BuiltInRole::Builder => BUILDER_ROLE_TEMPLATE,
            BuiltInRole::Verifier => VERIFIER_ROLE_TEMPLATE,
            BuiltInRole::General => GENERAL_ROLE_TEMPLATE,
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.template,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.template,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.template,
        }
    }

    /// Canonical tool allowlist for this role.
    pub fn allowed_tools(&self) -> &'static [&'static str] {
        match self {
            BuiltInRole::Researcher => RESEARCHER_ALLOWED_TOOLS,
            BuiltInRole::Operator => OPERATOR_ALLOWED_TOOLS,
            BuiltInRole::Builder => BUILDER_ALLOWED_TOOLS,
            BuiltInRole::Verifier => VERIFIER_ALLOWED_TOOLS,
            BuiltInRole::General => GENERAL_ALLOWED_TOOLS,
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.allowed_tools,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.allowed_tools,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.allowed_tools,
        }
    }

    pub fn allows_tool(&self, tool_name: &str) -> bool {
        self.allowed_tools().contains(&tool_name)
    }

    /// Default execution limits for this role.
    pub fn default_limits(&self) -> RoleLimits {
        match self {
            BuiltInRole::Researcher => RoleLimits {
                max_tool_steps: 8,
                max_duration_secs: 90,
            },
            BuiltInRole::Operator => RoleLimits {
                max_tool_steps: 10,
                max_duration_secs: 120,
            },
            BuiltInRole::Builder => RoleLimits {
                max_tool_steps: 12,
                max_duration_secs: 150,
            },
            BuiltInRole::Verifier => RoleLimits {
                max_tool_steps: 6,
                max_duration_secs: 60,
            },
            BuiltInRole::General => RoleLimits {
                max_tool_steps: 10,
                max_duration_secs: 120,
            },
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.default_limits,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.default_limits,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.default_limits,
        }
    }

    /// Default domain acceptance criteria guidance for specialist roles (used when callers omit explicit criteria).
    pub fn default_acceptance_criteria(&self) -> Option<&'static str> {
        match self {
            BuiltInRole::ResearchScientist => {
                Some(RESEARCH_SCIENTIST_PROFILE.default_acceptance_criteria)
            }
            BuiltInRole::SoftwareEngineer => {
                Some(SOFTWARE_ENGINEER_PROFILE.default_acceptance_criteria)
            }
            BuiltInRole::OperationsSpecialist => {
                Some(OPERATIONS_SPECIALIST_PROFILE.default_acceptance_criteria)
            }
            _ => None,
        }
    }

    /// Computes effective child run limits as `min(role_default, requested, parent_remaining)`.
    /// Guarantees a child run can NEVER exceed the parent's remaining step or time budget.
    pub fn effective_limits(
        &self,
        requested_steps: Option<u32>,
        requested_duration_secs: Option<u64>,
        parent_remaining_steps: u32,
        parent_remaining_duration_secs: u64,
    ) -> RoleLimits {
        let defaults = self.default_limits();
        let steps_cap = requested_steps
            .map(|req| defaults.max_tool_steps.min(req))
            .unwrap_or(defaults.max_tool_steps);
        let duration_cap = requested_duration_secs
            .map(|req| defaults.max_duration_secs.min(req))
            .unwrap_or(defaults.max_duration_secs);

        RoleLimits {
            max_tool_steps: steps_cap.min(parent_remaining_steps),
            max_duration_secs: duration_cap.min(parent_remaining_duration_secs),
        }
    }
}

/// Validated `delegate` tool invocation arguments (Section 6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct DelegateRequest {
    pub task: String,
    pub role: BuiltInRole,
    #[serde(default)]
    pub acceptance_criteria: Option<String>,
    #[serde(default)]
    pub max_tool_steps: Option<u32>,
    #[serde(default)]
    pub max_duration_secs: Option<u64>,
}

/// Canonical status of a delegated subtask returned to the parent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegateStatus {
    Completed,
    Incomplete,
    Failed,
    Cancelled,
}

/// Canonical `{ status, conclusion, evidence }` result of a delegated subtask (Section 6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DelegateResult {
    pub status: DelegateStatus,
    pub conclusion: String,
    pub evidence: Vec<String>,
}

impl DelegateResult {
    pub fn new(
        status: DelegateStatus,
        conclusion: impl Into<String>,
        evidence: Vec<String>,
    ) -> Self {
        Self {
            status,
            conclusion: conclusion.into(),
            evidence,
        }
    }
}

/// Rich serialized tool payload emitted back to the parent run and UI, preserving exact
/// `{ status, conclusion, evidence }` top-level keys alongside role and verification metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DelegateToolPayload {
    #[serde(flatten)]
    pub result: DelegateResult,
    pub role: BuiltInRole,
    pub child_run_id: String,
    pub rework_attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_feedback: Option<String>,
}

/// JSON Schema shared mechanically by both OpenAI and Claude tool specs for `delegate`.
pub fn delegate_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "task": {
                "type": "string",
                "description": "Self-contained subtask brief for the child run (it does not receive full parent conversation history)."
            },
            "role": {
                "type": "string",
                "enum": [
                    "researcher",
                    "operator",
                    "builder",
                    "verifier",
                    "general",
                    "research_scientist",
                    "software_engineer",
                    "operations_specialist"
                ],
                "description": "Built-in role defining the child run's read-only template, allowed toolset, and default limits."
            },
            "acceptance_criteria": {
                "type": "string",
                "description": "Optional verifiable acceptance criteria. When provided, an independent verifier child run automatically checks the deliverable and triggers up to 1 rework pass if unmet."
            },
            "max_tool_steps": {
                "type": "integer",
                "minimum": MIN_DELEGATE_TOOL_STEPS,
                "maximum": MAX_DELEGATE_TOOL_STEPS,
                "description": "Optional tool-step budget cap (clamped to min(role_default, requested, parent_remaining))."
            },
            "max_duration_secs": {
                "type": "integer",
                "minimum": MIN_DELEGATE_DURATION_SECS,
                "maximum": MAX_DELEGATE_DURATION_SECS,
                "description": "Optional wall-clock timeout in seconds (clamped to min(role_default, requested, parent_remaining))."
            }
        },
        "required": ["task", "role"],
        "additionalProperties": false
    })
}

/// Strictly parses and validates raw JSON tool arguments for `delegate`.
pub fn parse_delegate_args(raw_json: &str) -> AppResult<DelegateRequest> {
    let parsed: DelegateRequest = serde_json::from_str(raw_json).map_err(|err| {
        AppError::InvalidInput(format!("Invalid arguments for delegate tool: {err}"))
    })?;

    let task = parsed.task.trim().to_string();
    if task.is_empty() {
        return Err(AppError::InvalidInput(
            "delegate tool requires a non-empty 'task' brief".to_string(),
        ));
    }
    if task.chars().count() > MAX_DELEGATE_TASK_CHARS {
        return Err(AppError::InvalidInput(format!(
            "delegate 'task' exceeds maximum length of {MAX_DELEGATE_TASK_CHARS} characters"
        )));
    }

    let acceptance_criteria = match parsed.acceptance_criteria {
        Some(raw) => {
            let trimmed = raw.trim().to_string();
            if trimmed.is_empty() {
                None
            } else if trimmed.chars().count() > MAX_ACCEPTANCE_CRITERIA_CHARS {
                return Err(AppError::InvalidInput(format!(
                    "delegate 'acceptance_criteria' exceeds maximum length of {MAX_ACCEPTANCE_CRITERIA_CHARS} characters"
                )));
            } else {
                Some(trimmed)
            }
        }
        None => None,
    };

    if let Some(steps) = parsed.max_tool_steps {
        if !(MIN_DELEGATE_TOOL_STEPS..=MAX_DELEGATE_TOOL_STEPS).contains(&steps) {
            return Err(AppError::InvalidInput(format!(
                "delegate 'max_tool_steps' must be between {MIN_DELEGATE_TOOL_STEPS} and {MAX_DELEGATE_TOOL_STEPS} (got {steps})"
            )));
        }
    }

    if let Some(secs) = parsed.max_duration_secs {
        if !(MIN_DELEGATE_DURATION_SECS..=MAX_DELEGATE_DURATION_SECS).contains(&secs) {
            return Err(AppError::InvalidInput(format!(
                "delegate 'max_duration_secs' must be between {MIN_DELEGATE_DURATION_SECS} and {MAX_DELEGATE_DURATION_SECS} (got {secs})"
            )));
        }
    }

    Ok(DelegateRequest {
        task,
        role: parsed.role,
        acceptance_criteria,
        max_tool_steps: parsed.max_tool_steps,
        max_duration_secs: parsed.max_duration_secs,
    })
}

/// Validates whether a string is a structurally valid `StoredOutput` or artifact reference ID.
/// Rejects empty strings, whitespace/prose sentences, or verbal claims like `"verified"` / `"ok"`.
pub fn is_valid_evidence_ref(reference: &str) -> bool {
    let trimmed = reference.trim();
    if trimmed.len() < 5 || trimmed.len() > 128 {
        return false;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.'))
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let Some(prefix) = VALID_EVIDENCE_PREFIXES
        .iter()
        .find(|p| lower.starts_with(**p))
    else {
        return false;
    };
    let suffix = &trimmed[prefix.len()..];
    !suffix.is_empty() && suffix.bytes().any(|b| b.is_ascii_alphanumeric())
}

fn filter_valid_evidence<F>(raw_evidence: Vec<String>, mut extra_check: F) -> Vec<String>
where
    F: FnMut(&str) -> bool,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in raw_evidence {
        let trimmed = item.trim();
        if !is_valid_evidence_ref(trimmed) || !extra_check(trimmed) {
            continue;
        }
        let owned = trimmed.to_string();
        if seen.insert(owned.clone()) {
            out.push(owned);
        }
    }
    out
}

fn downgrade_missing_evidence(
    mut result: DelegateResult,
    valid_evidence: Vec<String>,
) -> DelegateResult {
    result.evidence = valid_evidence;
    if result.status == DelegateStatus::Completed && result.evidence.is_empty() {
        result.status = DelegateStatus::Incomplete;
        let notice = "[Evidence check failed: completion requires at least one valid StoredOutput or artifact reference ID; verbal-only claims are marked incomplete.]";
        if result.conclusion.trim().is_empty() {
            result.conclusion = notice.to_string();
        } else if !result.conclusion.contains("Evidence check failed") {
            result.conclusion = format!("{}\n\n{notice}", result.conclusion.trim_end());
        }
    }
    result
}

/// Code-enforced evidence rule (Section 6.3): a `DelegateResult` claiming
/// `DelegateStatus::Completed` keeps that status only when at least one structurally valid
/// evidence reference ID (`ref_*`, `artifact_*`, `out_*`, etc.) actually exists in `store` AND
/// belongs to `conversation_id` (P1 ownership isolation); otherwise it is downgraded to
/// `Incomplete`. Purely verbal conclusions and fabricated or cross-conversation reference
/// strings of any prefix are never accepted as completed.
pub fn enforce_evidence_requirement_with_store(
    result: DelegateResult,
    store: &dyn Store,
    conversation_id: &str,
) -> DelegateResult {
    let valid_evidence = filter_valid_evidence(result.evidence.clone(), |id| {
        match store.get_stored_output_for_conversation(conversation_id, id) {
            Ok(_) => true,
            Err(AppError::NotFound(_)) => false,
            Err(err) => {
                tracing::warn!(
                    code = err.code(),
                    conversation_id = %conversation_id,
                    ref_id = %id,
                    error = %err,
                    "Failed to verify delegate evidence ownership; rejecting candidate ref"
                );
                false
            }
        }
    });
    downgrade_missing_evidence(result, valid_evidence)
}

#[cfg(test)]
mod tests {
    use kernel::StoredOutput;
    use store::SqliteStore;

    use super::*;
    use crate::tools::registry::DELEGATE_TOOL_NAME;

    fn fnv1a_64(bytes: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Single-character-sensitive snapshot test for all 5 versioned built-in role templates (M8 v2).
    /// Modifying any single byte in any `roles/*_v2.md` file fails this test immediately.
    #[test]
    fn stage6_builtin_role_templates_exact_byte_snapshots() {
        let expected: [(BuiltInRole, usize, u64); 5] = [
            (BuiltInRole::Researcher, 1017, 0x1d02_e6da_2110_1b6c),
            (BuiltInRole::Operator, 1034, 0x3274_33b2_d108_cd36),
            (BuiltInRole::Builder, 1041, 0x0e10_3d7a_e69e_8e61),
            (BuiltInRole::Verifier, 674, 0x2102_8dbe_ee91_2696),
            (BuiltInRole::General, 986, 0x4ebf_02ae_a49f_e662),
        ];

        assert_eq!(BuiltInRole::ALL.len(), 8);
        for (role, expected_len, expected_hash) in expected {
            assert_eq!(role.template_version(), "v2");
            let tpl = role.prompt_template();
            assert_eq!(
                tpl.len(),
                expected_len,
                "{}_v2.md byte length changed; bump version & review intentionally",
                role.as_str()
            );
            assert_eq!(
                fnv1a_64(tpl.as_bytes()),
                expected_hash,
                "{}_v2.md FNV-1a hash changed; any 1-char edit must be explicitly reviewed",
                role.as_str()
            );
            assert!(tpl.starts_with("[LAYER 3: ROLE — "));
            assert!(tpl.contains(" v2]"));
        }
    }

    #[test]
    fn stage6_builtin_role_allowlists_and_parent_clamped_limits() {
        // No built-in child role may recursively call `delegate` or `request_capability`.
        for role in BuiltInRole::ALL {
            assert!(
                !role.allows_tool(DELEGATE_TOOL_NAME),
                "role {:?} must not allow recursive delegate",
                role
            );
            assert!(
                !role.allows_tool("request_capability"),
                "role {:?} must not allow request_capability",
                role
            );
            assert!(
                !role.allows_tool("remember"),
                "role {:?} must not allow long-term memory write (remember) per M8 v2",
                role
            );
            assert!(
                role.allows_tool("fetch_ref") && role.allows_tool("retrieve"),
                "role {:?} must allow fetch_ref and retrieve",
                role
            );
        }

        // Researcher is strictly read-only (no ssh_exec or remember).
        assert!(!BuiltInRole::Researcher.allows_tool("ssh_exec"));
        assert!(!BuiltInRole::Researcher.allows_tool("remember"));
        assert!(BuiltInRole::Researcher.allows_tool("ego_browser_run"));

        // Verifier cannot mutate long-term memory.
        assert!(!BuiltInRole::Verifier.allows_tool("remember"));
        assert!(BuiltInRole::Verifier.allows_tool("ssh_exec"));

        // Effective limits clamp strictly to min(role_default, requested, parent_remaining).
        let clamped_by_parent = BuiltInRole::Builder.effective_limits(Some(10), Some(100), 4, 30);
        assert_eq!(
            clamped_by_parent,
            RoleLimits {
                max_tool_steps: 4,
                max_duration_secs: 30,
            }
        );

        let clamped_by_role = BuiltInRole::Verifier.effective_limits(Some(20), Some(300), 15, 250);
        assert_eq!(
            clamped_by_role,
            RoleLimits {
                max_tool_steps: 6,
                max_duration_secs: 60,
            }
        );

        let clamped_by_request = BuiltInRole::General.effective_limits(Some(3), Some(25), 20, 200);
        assert_eq!(
            clamped_by_request,
            RoleLimits {
                max_tool_steps: 3,
                max_duration_secs: 25,
            }
        );
    }

    #[test]
    fn stage6_parse_delegate_args_validates_strictly() {
        let ok = parse_delegate_args(
            r#"{
                "task": "  Inspect nginx health and gather logs  ",
                "role": "operator",
                "acceptance_criteria": "  Include ref_ssh_ output proving nginx is active  ",
                "max_tool_steps": 5,
                "max_duration_secs": 45
            }"#,
        )
        .expect("valid delegate args");
        assert_eq!(ok.task, "Inspect nginx health and gather logs");
        assert_eq!(ok.role, BuiltInRole::Operator);
        assert_eq!(
            ok.acceptance_criteria.as_deref(),
            Some("Include ref_ssh_ output proving nginx is active")
        );
        assert_eq!(ok.max_tool_steps, Some(5));
        assert_eq!(ok.max_duration_secs, Some(45));

        // Blank acceptance_criteria normalizes to None.
        let minimal = parse_delegate_args(
            r#"{"task":"Summarize docs","role":"researcher","acceptance_criteria":"   "}"#,
        )
        .expect("minimal delegate args");
        assert_eq!(minimal.acceptance_criteria, None);
        assert_eq!(minimal.max_tool_steps, None);

        // Rejects empty task, unknown fields, invalid role, and out-of-range limits.
        assert!(parse_delegate_args(r#"{"task":"   ","role":"general"}"#).is_err());
        assert!(parse_delegate_args(r#"{"task":"hi","role":"superuser"}"#).is_err());
        assert!(parse_delegate_args(r#"{"task":"hi","role":"general","extra":1}"#).is_err());
        assert!(
            parse_delegate_args(r#"{"task":"hi","role":"general","max_tool_steps":0}"#).is_err()
        );
        assert!(
            parse_delegate_args(r#"{"task":"hi","role":"general","max_duration_secs":2}"#).is_err()
        );
    }

    #[test]
    fn stage6_store_backed_evidence_check_downgrades_verbal_only_completion_to_incomplete() {
        let store = SqliteStore::open_in_memory().expect("store");
        let conv_a = store
            .create_conversation(Some("Conv A".to_string()), None, None)
            .expect("conv A");
        let conv_b = store
            .create_conversation(Some("Conv B".to_string()), None, None)
            .expect("conv B");

        // 1. Empty evidence -> forced Incomplete.
        let verbal_only = enforce_evidence_requirement_with_store(
            DelegateResult::new(DelegateStatus::Completed, "All checks passed.", Vec::new()),
            &store,
            &conv_a.id,
        );
        assert_eq!(verbal_only.status, DelegateStatus::Incomplete);
        assert!(verbal_only.evidence.is_empty());
        assert!(verbal_only.conclusion.contains("Evidence check failed"));

        // 2. Non-reference prose strings -> filtered out and forced Incomplete.
        let fake_prose = enforce_evidence_requirement_with_store(
            DelegateResult::new(
                DelegateStatus::Completed,
                "Done!",
                vec![
                    "verified by me".to_string(),
                    "ok".to_string(),
                    "ref_".to_string(),
                    "   ".to_string(),
                ],
            ),
            &store,
            &conv_a.id,
        );
        assert_eq!(fake_prose.status, DelegateStatus::Incomplete);
        assert!(fake_prose.evidence.is_empty());

        // 3. Fabricated IDs of ANY prefix AND cross-conversation refs are rejected (P1).
        let fabricated = enforce_evidence_requirement_with_store(
            DelegateResult::new(
                DelegateStatus::Completed,
                "Claimed ref",
                vec![
                    "ref_tool_does_not_exist".to_string(),
                    "artifact_fake_01".to_string(),
                    "out_hallucinated_99".to_string(),
                ],
            ),
            &store,
            &conv_a.id,
        );
        assert_eq!(fabricated.status, DelegateStatus::Incomplete);
        assert!(fabricated.evidence.is_empty());

        // Persisting the actual StoredOutput under conv_a lets conv_a pass, while conv_b MUST fail.
        store
            .save_stored_output_for_conversation(
                Some(&conv_a.id),
                &StoredOutput {
                    ref_id: "ref_tool_real01".to_string(),
                    source: "tool:ssh_exec".to_string(),
                    preview: "nginx active".to_string(),
                    content: "active (running)".to_string(),
                    total_chars: 16,
                    created_at: "2026-12-01T00:00:00Z".to_string(),
                },
            )
            .expect("save offloaded ref");

        let cross_conv = enforce_evidence_requirement_with_store(
            DelegateResult::new(
                DelegateStatus::Completed,
                "Claimed A's ref from B",
                vec!["ref_tool_real01".to_string()],
            ),
            &store,
            &conv_b.id,
        );
        assert_eq!(
            cross_conv.status,
            DelegateStatus::Incomplete,
            "delegate in conversation B must not cite conversation A's stored output as evidence"
        );
        assert!(cross_conv.evidence.is_empty());

        // 4. Stored outputs of this conversation keep it Completed; prose is dropped and
        //    repeated IDs are deduplicated in first-seen order.
        store
            .save_stored_output_for_conversation(
                Some(&conv_a.id),
                &StoredOutput {
                    ref_id: "ref_tool_real02".to_string(),
                    source: "tool:ssh_exec".to_string(),
                    preview: "disk ok".to_string(),
                    content: "/dev/sda1 40%".to_string(),
                    total_chars: 13,
                    created_at: "2026-12-01T00:00:00Z".to_string(),
                },
            )
            .expect("save second offloaded ref");
        let real_backed = enforce_evidence_requirement_with_store(
            DelegateResult::new(
                DelegateStatus::Completed,
                "Confirmed active",
                vec![
                    "ref_tool_real01".to_string(),
                    "ref_tool_real01".to_string(),
                    "not a ref".to_string(),
                    "ref_tool_real02".to_string(),
                ],
            ),
            &store,
            &conv_a.id,
        );
        assert_eq!(real_backed.status, DelegateStatus::Completed);
        assert_eq!(
            real_backed.evidence,
            vec!["ref_tool_real01".to_string(), "ref_tool_real02".to_string()]
        );
    }
}
