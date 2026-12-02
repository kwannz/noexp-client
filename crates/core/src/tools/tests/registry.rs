use super::*;
use crate::tools::computer_tools::computer_tool_specs;
use crate::tools::delegate::BuiltInRole;
use crate::tools::plan_tools::plan_tool_specs;
use crate::tools::spec::{
    active_tool_specs_for_run, active_tool_specs_with_flags, offered_load_skill_spec,
    workspace_tool_specs,
};
use kernel::{PermissionMode, WorkflowStage, WorkflowState};

fn every_flag_combination() -> Vec<ActiveToolFlags> {
    (0u8..128)
        .map(|bits| ActiveToolFlags {
            enable_browser: bits & 1 != 0,
            enable_ssh: bits & 2 != 0,
            has_offloaded_refs: bits & 4 != 0,
            has_mounted_palaces: bits & 8 != 0,
            has_writable_palace: bits & 16 != 0,
            allow_request_capability: bits & 32 != 0,
            allow_computer_requests: bits & 64 != 0,
        })
        .collect()
}

/// The registry entry for an offered spec must be the one that built it, schema and all.
fn assert_resolves(spec: &ToolSpec, flags: &ActiveToolFlags) -> &'static ToolDescriptor {
    let tool = lookup(spec.name)
        .unwrap_or_else(|| panic!("offered tool '{}' is missing from the registry", spec.name));
    assert_eq!(&tool.spec(flags), spec, "registry spec for '{}'", spec.name);
    tool
}

#[test]
fn every_tool_offered_to_the_main_run_resolves_in_the_registry() {
    for flags in every_flag_combination() {
        for spec in active_tool_specs_for_run(flags, true, None) {
            assert_resolves(&spec, &flags);
        }
        for spec in active_tool_specs_with_flags(flags) {
            assert_resolves(&spec, &flags);
        }
    }
    let defaults = ActiveToolFlags::default();
    let workflow = WorkflowState {
        stage: WorkflowStage::Execute,
        ..WorkflowState::default()
    };
    let mut fixed = vec![offered_load_skill_spec()];
    fixed.extend(workspace_tool_specs());
    fixed.extend(computer_tool_specs());
    fixed.extend(plan_tool_specs(PermissionMode::Plan, None));
    fixed.extend(plan_tool_specs(
        PermissionMode::Collaborate,
        Some(&workflow),
    ));
    let names: Vec<&str> = fixed.iter().map(|spec| spec.name).collect();
    assert_eq!(
        names.len(),
        1 + 6 + 3 + 2,
        "load_skill, six workspace, three desktop and two plan tools are offered: {names:?}"
    );
    for spec in &fixed {
        assert_resolves(spec, &defaults);
    }
    // Every registry entry is reachable from some builder, and the names are distinct.
    let mut offered: Vec<&str> = active_tool_specs_for_run(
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
    .iter()
    .map(|spec| spec.name)
    .chain(names)
    .collect();
    offered.sort_unstable();
    let mut registered: Vec<&str> = REGISTRY.iter().map(|tool| tool.name).collect();
    registered.sort_unstable();
    assert_eq!(offered, registered);
}

#[test]
fn every_tool_offered_to_a_sub_run_resolves_and_may_be_called_by_child_runs() {
    for flags in every_flag_combination() {
        for role in BuiltInRole::ALL {
            for spec in active_tool_specs_for_run(flags, true, Some(role)) {
                let tool = assert_resolves(&spec, &flags);
                assert!(
                    tool.child_runs_may_call(),
                    "{role:?} is offered '{}', which child runs cannot call",
                    spec.name
                );
            }
        }
    }
    for spec in workspace_tool_specs() {
        assert!(assert_resolves(&spec, &ActiveToolFlags::default()).child_runs_may_call());
    }
}

#[test]
fn escalation_and_main_run_tools_are_kept_from_child_runs() {
    let parent_only: Vec<&str> = REGISTRY
        .iter()
        .filter(|tool| !tool.child_runs_may_call())
        .map(|tool| tool.name)
        .collect();
    assert_eq!(
        parent_only,
        [
            REQUEST_CAPABILITY_TOOL_NAME,
            DELEGATE_TOOL_NAME,
            LOAD_SKILL_TOOL_NAME,
            SUBMIT_PLAN_TOOL_NAME,
            UPDATE_PLAN_STEP_TOOL_NAME,
            COMPUTER_OBSERVE_TOOL_NAME,
            COMPUTER_ACT_TOOL_NAME,
            COMPUTER_SCREENSHOT_TOOL_NAME,
        ]
    );
    let mutating: Vec<&str> = REGISTRY
        .iter()
        .filter(|tool| tool.mutates_workspace())
        .map(|tool| tool.name)
        .collect();
    assert_eq!(
        mutating,
        [
            WORKSPACE_EDIT_TOOL_NAME,
            WORKSPACE_WRITE_TOOL_NAME,
            WORKSPACE_TERMINAL_TOOL_NAME
        ]
    );
    assert!(lookup("plugin.fs.read").is_none());
    assert!(lookup("eval_js").is_none());
}
