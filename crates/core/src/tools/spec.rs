use serde_json::{json, Value};

/// Single canonical tool declaration (Rule 5 / A-07).
/// Both OpenAI (`type: "function"`) and Anthropic Claude (`input_schema`) tool lists
/// are generated mechanically from this table so schemas and descriptions can never drift.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

impl ToolSpec {
    pub fn to_openai_value(&self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters,
            }
        })
    }

    pub fn to_claude_value(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "input_schema": self.parameters,
        })
    }
}

/// Returns the active canonical `ToolSpec` list for a run's enabled capabilities.
pub fn active_tool_specs(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<ToolSpec> {
    let mut specs = Vec::new();

    if enable_browser {
        specs.push(ToolSpec {
            name: "ego_browser_run",
            description: "Execute a compound batch of structured browser actions (navigate, wait, fill, click, snapshot) inside an isolated browser session.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "space_id": {
                        "type": "string",
                        "description": "Optional existing browser session ID; allocated automatically if omitted."
                    },
                    "actions": {
                        "type": "array",
                        "items": { "type": "object" },
                        "description": "Ordered BrowserAction pipeline (navigate, wait, fill, click, snapshot)."
                    },
                    "task_done_cleanup": {
                        "type": "boolean",
                        "description": "Set true on the final step to release cached snapshot and screenshot state."
                    }
                },
                "required": ["actions"],
                "additionalProperties": false
            }),
        });
    }

    if enable_ssh {
        specs.push(ToolSpec {
            name: "ssh_exec",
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
        });
    }

    if enable_browser || enable_ssh || has_offloaded_refs {
        specs.push(ToolSpec {
            name: "fetch_ref",
            description: "Retrieve the full raw payload of a stored oversized tool or SSH output by ref_id.",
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
        });
    }

    specs
}

pub fn to_openai_tools(specs: &[ToolSpec]) -> Vec<Value> {
    specs.iter().map(ToolSpec::to_openai_value).collect()
}

pub fn to_claude_tools(specs: &[ToolSpec]) -> Vec<Value> {
    specs.iter().map(ToolSpec::to_claude_value).collect()
}

pub fn build_openai_tools(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<Value> {
    to_openai_tools(&active_tool_specs(
        enable_browser,
        enable_ssh,
        has_offloaded_refs,
    ))
}

pub fn build_claude_tools(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<Value> {
    to_claude_tools(&active_tool_specs(
        enable_browser,
        enable_ssh,
        has_offloaded_refs,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a07_openai_and_claude_tool_schemas_are_strictly_identical_across_all_flag_combinations() {
        for enable_browser in [false, true] {
            for enable_ssh in [false, true] {
                for has_offloaded_refs in [false, true] {
                    let specs = active_tool_specs(enable_browser, enable_ssh, has_offloaded_refs);
                    let openai = to_openai_tools(&specs);
                    let claude = to_claude_tools(&specs);

                    assert_eq!(openai.len(), specs.len());
                    assert_eq!(claude.len(), specs.len());

                    for ((spec, oa), cl) in specs.iter().zip(&openai).zip(&claude) {
                        assert_eq!(oa["type"], "function");
                        assert_eq!(oa["function"]["name"], spec.name);
                        assert_eq!(cl["name"], spec.name);
                        assert_eq!(oa["function"]["description"], spec.description);
                        assert_eq!(cl["description"], spec.description);
                        assert_eq!(oa["function"]["parameters"], spec.parameters);
                        assert_eq!(cl["input_schema"], spec.parameters);
                    }
                }
            }
        }

        // Security invariants in the single canonical spec table:
        let all = active_tool_specs(true, true, true);
        let serialized = serde_json::to_string(&to_openai_tools(&all)).expect("serialize tools");
        assert!(
            !serialized.contains("eval_js"),
            "S-03: eval_js must never appear in tool declarations"
        );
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
}
