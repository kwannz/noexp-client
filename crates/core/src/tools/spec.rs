use serde_json::{json, Value};

use crate::tools::delegate::{delegate_schema, BuiltInRole};
use crate::tools::registry::{
    ToolDescriptor, DELEGATE, DELEGATE_TOOL_NAME, EGO_BROWSER_RUN, EGO_BROWSER_RUN_TOOL_NAME,
    FETCH_REF, FETCH_REF_TOOL_NAME, LOAD_SKILL, LOAD_SKILL_TOOL_NAME, REMEMBER, REMEMBER_TOOL_NAME,
    REQUEST_CAPABILITY, REQUEST_CAPABILITY_TOOL_NAME, RETRIEVE, RETRIEVE_TOOL_NAME, SSH_EXEC,
    SSH_EXEC_TOOL_NAME, WORKSPACE_EDIT_TOOL_NAME, WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME, WORKSPACE_READ_TOOL_NAME, WORKSPACE_TERMINAL_TOOL_NAME,
    WORKSPACE_TOOLS, WORKSPACE_WRITE_TOOL_NAME,
};
use crate::tools::request_capability::request_capability_schema;
use crate::tools::workspace_edit::workspace_edit_schema;
use crate::tools::workspace_search::{workspace_glob_schema, workspace_grep_schema};
use crate::tools::workspace_tools::{
    workspace_read_schema, workspace_terminal_schema, workspace_write_schema,
};

/// Single canonical tool declaration (Rule 5 / A-07).
/// Each enabled tool is serialized into the Responses function schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

pub(crate) fn response_tool(name: &str, description: &str, parameters: &Value) -> Value {
    json!({"type":"function","name":name,"description":description,"parameters":parameters,"strict":false})
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActiveToolFlags {
    pub enable_browser: bool,
    pub enable_ssh: bool,
    pub has_offloaded_refs: bool,
    pub has_mounted_palaces: bool,
    pub has_writable_palace: bool,
    pub allow_request_capability: bool,
    pub allow_computer_requests: bool,
}

/// Returns the active canonical `ToolSpec` list for all enabled run capabilities.
pub fn active_tool_specs_with_flags(flags: ActiveToolFlags) -> Vec<ToolSpec> {
    let offered: [(bool, &ToolDescriptor); 6] = [
        (flags.enable_browser, &EGO_BROWSER_RUN),
        (flags.enable_ssh, &SSH_EXEC),
        (
            flags.enable_browser || flags.enable_ssh || flags.has_offloaded_refs,
            &FETCH_REF,
        ),
        (flags.has_mounted_palaces, &RETRIEVE),
        (flags.has_writable_palace, &REMEMBER),
        (flags.allow_request_capability, &REQUEST_CAPABILITY),
    ];
    offered
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, tool)| tool.spec(&flags))
        .collect()
}

pub(crate) fn ego_browser_run_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: EGO_BROWSER_RUN_TOOL_NAME,
        description: "Execute a compound batch of structured browser actions (navigate, wait, fill, click, snapshot, screenshot) inside the conversation's persistent browsing space. Screenshots are off by default unless requested.",
        parameters: json!({
            "type": "object",
            "properties": {
                "space_id": {
                    "type": "string",
                    "description": "Optional existing browser session ID; reuses the conversation space or allocates one automatically if omitted."
                },
                "actions": {
                    "type": "array",
                    "items": { "type": "object" },
                    "description": "Ordered BrowserAction pipeline (navigate, wait, fill, click, snapshot, screenshot)."
                },
                "capture_screenshot": {
                    "type": "boolean",
                    "description": "Set true ONLY when visual confirmation via screenshot is explicitly needed (default false)."
                },
                "task_done_cleanup": {
                    "type": "boolean",
                    "description": "Set true to clear cached snapshot/screenshot state without closing the space."
                },
                "finish_space": {
                    "type": "boolean",
                    "description": "Set true ONLY when the user explicitly states this browsing goal is finished and the space should be closed."
                }
            },
            "required": ["actions"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn ssh_exec_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: SSH_EXEC_TOOL_NAME,
        description: "Execute a shell command on a user-configured SSH host. Inspect with read-only diagnostics before any mutating command; high-risk or read-only-violating commands require user confirmation.",
        parameters: json!({
            "type": "object",
            "properties": {
                "profile_id": {
                    "type": "string",
                    "description": "ID of an SSH host configured by the user (models cannot specify raw aliases or SSH flags)."
                },
                "command": {
                    "type": "string",
                    "description": "Shell command to execute remotely."
                }
            },
            "required": ["profile_id", "command"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn fetch_ref_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: FETCH_REF_TOOL_NAME,
        description:
            "Retrieve the full raw payload of a stored oversized tool or SSH output by ref_id.",
        parameters: json!({
            "type": "object",
            "properties": {
                "ref_id": {
                    "type": "string",
                    "description": "Stored output reference ID (e.g. ref_ssh_... or ref_tool_...)."
                }
            },
            "required": ["ref_id"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn retrieve_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: RETRIEVE_TOOL_NAME,
        description:
            "Search long-term memory entries across the conversation's mounted Memory Palaces.",
        parameters: json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Search query for relevant memories."
                },
                "palace": {
                    "type": "string",
                    "description": "Optional mounted palace ID to narrow search."
                },
                "room": {
                    "type": "string",
                    "description": "Optional room/topic filter inside the palace."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of hits to return (1-32)."
                }
            },
            "required": ["query"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn remember_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: REMEMBER_TOOL_NAME,
        description: "Save a durable fact or user preference into the conversation's default writable Memory Palace. Never save secrets or unverified claims from untrusted web pages without user approval.",
        parameters: json!({
            "type": "object",
            "properties": {
                "content": {
                    "type": "string",
                    "description": "Concise, self-contained fact or preference to remember."
                },
                "room": {
                    "type": "string",
                    "description": "Logical topic/room name (e.g. preferences, project, general)."
                },
                "palace": {
                    "type": "string",
                    "description": "Optional writable palace ID (must match the conversation's default writable palace)."
                }
            },
            "required": ["content"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn request_capability_tool_spec(flags: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: REQUEST_CAPABILITY_TOOL_NAME,
        description: "Request user confirmation to temporarily enable an available capability for the current conversation when needed by the user's task.",
        parameters: request_capability_schema(flags.allow_computer_requests),
    }
}

/// Canonical `ToolSpec` declarations for sandboxed local workspace tools (v0.4.0).
pub fn workspace_tool_specs() -> Vec<ToolSpec> {
    WORKSPACE_TOOLS
        .iter()
        .map(|tool| tool.spec(&ActiveToolFlags::default()))
        .collect()
}

pub(crate) fn workspace_read_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: WORKSPACE_READ_TOOL_NAME,
        description: "Read a file inside the bound project workspace or Git worktree (sandboxed; rejects traversal and sensitive secret files).",
        parameters: workspace_read_schema(),
    }
}

pub(crate) fn workspace_glob_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: WORKSPACE_GLOB_TOOL_NAME,
        description: "Find files in the bound workspace matching a glob pattern (pure Rust, respects .gitignore, skips .git/.worktrees and sensitive files, sorted by mtime desc).",
        parameters: workspace_glob_schema(),
    }
}

pub(crate) fn workspace_grep_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: WORKSPACE_GREP_TOOL_NAME,
        description: "Search file contents in the bound workspace using a bounded-NFA regex or literal string (pure Rust, respects .gitignore, skips binary/>5MiB and sensitive files).",
        parameters: workspace_grep_schema(),
    }
}

pub(crate) fn workspace_edit_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: WORKSPACE_EDIT_TOOL_NAME,
        description: "Surgically replace exact text in an existing workspace file (requires prior workspace_read_file, rejects empty/ambiguous matches, writes atomically).",
        parameters: workspace_edit_schema(),
    }
}

pub(crate) fn workspace_write_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: WORKSPACE_WRITE_TOOL_NAME,
        description: "Write a file inside the bound project workspace or Git worktree (governed by the active 4-tier PermissionMode and sandbox).",
        parameters: workspace_write_schema(),
    }
}

pub(crate) fn workspace_terminal_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: WORKSPACE_TERMINAL_TOOL_NAME,
        description: "Execute a shell command in the bound project workspace or Git worktree (governed by PermissionMode, prefix allow/deny rules, and Fixed safety baseline).",
        parameters: workspace_terminal_schema(),
    }
}

/// Canonical `ToolSpec` for R9 on-demand `load_skill(name)` tool (Card 6.2).
pub(crate) fn load_skill_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: LOAD_SKILL_TOOL_NAME,
        description: "Load the full instructions body of a skill or role card on demand by name. Workspace-level .noexp/skills require one-time user confirmation before first load.",
        parameters: json!({
            "type": "object",
            "properties": {
                "name": {
                    "type": "string",
                    "description": "Exact skill or role name from the available skills list."
                }
            },
            "required": ["name"],
            "additionalProperties": false
        }),
    }
}

/// The `load_skill` declaration offered to every main run.
pub(crate) fn offered_load_skill_spec() -> ToolSpec {
    LOAD_SKILL.spec(&ActiveToolFlags::default())
}

/// Canonical `ToolSpec` for `delegate` (Section 6.3).
pub(crate) fn delegate_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: DELEGATE_TOOL_NAME,
        description: "Delegate a self-contained subtask to an isolated child run using a built-in role ('researcher', 'operator', 'builder', 'verifier', 'general', 'research_scientist', 'software_engineer', or 'operations_specialist'). When acceptance_criteria are provided, an independent verifier automatically checks the deliverable and triggers up to 1 rework pass if unmet.",
        parameters: delegate_schema(),
    }
}

/// Filters a canonical `ToolSpec` list to only the tools allowed for a delegated child `BuiltInRole`.
/// Automatically strips `delegate` (preventing recursive delegation) and any out-of-scope tools.
pub fn filter_tool_specs_for_role(specs: Vec<ToolSpec>, role: BuiltInRole) -> Vec<ToolSpec> {
    specs
        .into_iter()
        .filter(|spec| role.allows_tool(spec.name))
        .collect()
}

/// Builds the canonical `ToolSpec` list for a root or child run (Section 6.3):
/// - Root runs (`role_filter == None`) receive `delegate` when `allow_delegate == true`.
/// - Child runs (`role_filter == Some(role)`) are strictly filtered through `role.allows_tool`,
///   guaranteeing `verifier` and other non-delegating roles never see `delegate` or disallowed tools.
pub fn active_tool_specs_for_run(
    flags: ActiveToolFlags,
    allow_delegate: bool,
    role_filter: Option<BuiltInRole>,
) -> Vec<ToolSpec> {
    let mut specs = active_tool_specs_with_flags(flags);
    if allow_delegate && role_filter.is_none() {
        specs.push(DELEGATE.spec(&flags));
    }
    match role_filter {
        Some(role) => filter_tool_specs_for_role(specs, role),
        None => specs,
    }
}

/// Returns every canonical built-in tool spec in the single unified registry.
pub fn all_canonical_tool_specs() -> Vec<ToolSpec> {
    active_tool_specs_for_run(
        ActiveToolFlags {
            enable_browser: true,
            enable_ssh: true,
            has_offloaded_refs: true,
            has_mounted_palaces: true,
            has_writable_palace: true,
            allow_request_capability: true,
            allow_computer_requests: true,
        },
        true,
        None,
    )
}

pub fn response_tools(specs: &[ToolSpec]) -> Vec<Value> {
    specs
        .iter()
        .map(|tool| response_tool(tool.name, tool.description, &tool.parameters))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a07_responses_tool_schemas_preserve_enabled_tool_parameters() {
        for enable_browser in [false, true] {
            for enable_ssh in [false, true] {
                for has_offloaded_refs in [false, true] {
                    for has_mounted_palaces in [false, true] {
                        for allow_request_capability in [false, true] {
                            let specs = active_tool_specs_with_flags(ActiveToolFlags {
                                enable_browser,
                                enable_ssh,
                                has_offloaded_refs,
                                has_mounted_palaces,
                                has_writable_palace: has_mounted_palaces,
                                allow_request_capability,
                                allow_computer_requests: false,
                            });
                            let tools = response_tools(&specs);
                            assert_eq!(tools.len(), specs.len());
                            for (spec, tool) in specs.iter().zip(&tools) {
                                assert_eq!(tool["type"], "function");
                                assert_eq!(tool["name"], spec.name);
                                assert_eq!(tool["description"], spec.description);
                                assert_eq!(tool["parameters"], spec.parameters);
                            }
                        }
                    }
                }
            }
        }

        // Security invariants in the single canonical spec table:
        let all = active_tool_specs_with_flags(ActiveToolFlags {
            enable_browser: true,
            enable_ssh: true,
            has_offloaded_refs: true,
            has_mounted_palaces: true,
            has_writable_palace: true,
            allow_request_capability: true,
            allow_computer_requests: true,
        });
        let serialized = serde_json::to_string(&response_tools(&all)).expect("serialize tools");
        assert!(
            !serialized.contains("eval_js"),
            "S-03: eval_js must never appear in tool declarations"
        );
        for name in [
            "ego_browser_run",
            "ssh_exec",
            "fetch_ref",
            "retrieve",
            "remember",
            "request_capability",
        ] {
            assert!(
                all.iter().any(|s| s.name == name),
                "expected canonical tool spec '{name}'"
            );
        }
        let ssh_spec = all
            .iter()
            .find(|s| s.name == "ssh_exec")
            .expect("ssh_exec spec");
        assert_eq!(ssh_spec.parameters["additionalProperties"], json!(false));
        let props = ssh_spec.parameters["properties"]
            .as_object()
            .expect("ssh properties object");
        assert_eq!(props.len(), 2);
        assert!(props.contains_key("profile_id"));
        assert!(props.contains_key("command"));
    }

    #[test]
    fn stage6_responses_delegate_tool_is_filtered_for_child_roles() {
        let all_flags = ActiveToolFlags {
            enable_browser: true,
            enable_ssh: true,
            has_offloaded_refs: true,
            has_mounted_palaces: true,
            has_writable_palace: true,
            allow_request_capability: true,
            allow_computer_requests: true,
        };

        // Root run with allow_delegate=true exposes all 7 canonical tools identically in OpenAI & Claude.
        let root_specs = all_canonical_tool_specs();
        assert!(root_specs.iter().any(|s| s.name == DELEGATE_TOOL_NAME));
        assert_eq!(root_specs.len(), 7);

        let tools = response_tools(&root_specs);
        assert_eq!(tools.len(), root_specs.len());
        for (spec, tool) in root_specs.iter().zip(&tools) {
            assert_eq!(tool["type"], "function");
            assert_eq!(tool["name"], spec.name);
            assert_eq!(tool["description"], spec.description);
            assert_eq!(tool["parameters"], spec.parameters);
        }

        let delegate_spec = root_specs
            .iter()
            .find(|s| s.name == DELEGATE_TOOL_NAME)
            .expect("delegate spec");
        assert_eq!(
            delegate_spec.parameters["additionalProperties"],
            json!(false)
        );
        assert_eq!(
            delegate_spec.parameters["required"],
            json!(["task", "role"])
        );

        // Child runs MUST have `delegate` and `request_capability` stripped by role allowlist
        // even if caller passes allow_delegate=true!
        for role in BuiltInRole::ALL {
            let child_specs = active_tool_specs_for_run(all_flags, true, Some(role));
            let names: Vec<&str> = child_specs.iter().map(|s| s.name).collect();
            assert!(
                !names.contains(&DELEGATE_TOOL_NAME),
                "child role {:?} must never expose recursive delegate",
                role
            );
            assert!(
                !names.contains(&REQUEST_CAPABILITY_TOOL_NAME),
                "child role {:?} must never expose request_capability",
                role
            );
            for name in &names {
                assert!(
                    role.allows_tool(name),
                    "child role {:?} leaked disallowed tool '{}'",
                    role,
                    name
                );
            }
        }

        // Verifier specifically has read/verify tools only (no delegate, no remember).
        let verifier_names: Vec<&str> =
            active_tool_specs_for_run(all_flags, true, Some(BuiltInRole::Verifier))
                .iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            verifier_names,
            vec!["ego_browser_run", "ssh_exec", "fetch_ref", "retrieve"]
        );

        // Researcher specifically excludes ssh_exec, remember, delegate, request_capability.
        let researcher_names: Vec<&str> =
            active_tool_specs_for_run(all_flags, true, Some(BuiltInRole::Researcher))
                .iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            researcher_names,
            vec!["ego_browser_run", "fetch_ref", "retrieve"]
        );

        // Specialist roles: ResearchScientist is read-only; SoftwareEngineer & OperationsSpecialist
        // have SSH + memory recall without `remember`, recursive delegate, or request_capability (M8 v2).
        let scientist_names: Vec<&str> =
            active_tool_specs_for_run(all_flags, true, Some(BuiltInRole::ResearchScientist))
                .iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            scientist_names,
            vec!["ego_browser_run", "fetch_ref", "retrieve"]
        );

        let engineer_names: Vec<&str> =
            active_tool_specs_for_run(all_flags, true, Some(BuiltInRole::SoftwareEngineer))
                .iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            engineer_names,
            vec!["ego_browser_run", "ssh_exec", "fetch_ref", "retrieve"]
        );

        let ops_names: Vec<&str> =
            active_tool_specs_for_run(all_flags, true, Some(BuiltInRole::OperationsSpecialist))
                .iter()
                .map(|s| s.name)
                .collect();
        assert_eq!(
            ops_names,
            vec!["ego_browser_run", "ssh_exec", "fetch_ref", "retrieve"]
        );
    }
}
