pub mod backoff;
pub mod browser_ssh;
pub mod computer_control;
pub mod computer_tools;
pub mod delegate;
pub mod plan_tools;
pub mod plugin_tool;
pub mod remember;
pub mod request_capability;
pub mod retrieve;
pub mod routed_task_id;
pub mod spec;
pub mod specialist_roles;
pub mod ssh_manager;
pub mod ssh_reconnect;
pub mod ssh_trust;
pub mod workspace_edit;
pub mod workspace_search;
pub mod workspace_tools;

pub use delegate::{
    delegate_schema, enforce_evidence_requirement, enforce_evidence_requirement_with_store,
    is_valid_evidence_ref, parse_delegate_args, BuiltInRole, DelegateRequest, DelegateResult,
    DelegateStatus, DelegateToolPayload, RoleLimits, BUILDER_ROLE_TEMPLATE, DELEGATE_TOOL_NAME,
    GENERAL_ROLE_TEMPLATE, OPERATOR_ROLE_TEMPLATE, RESEARCHER_ROLE_TEMPLATE,
    ROLE_TEMPLATE_VERSION, VERIFIER_ROLE_TEMPLATE,
};
pub use plan_tools::{
    is_plan_tool_name, plan_tool_specs, submit_plan_schema, update_plan_step_schema,
    SubmitPlanArgs, SubmitPlanStepArgs, UpdatePlanStepArgs, UpdatePlanStepOutput,
    SUBMIT_PLAN_TOOL_NAME, UPDATE_PLAN_STEP_TOOL_NAME,
};
pub use plugin_tool::{
    assess_plugin_tool_call, build_plugin_default_ask_request, execute_plugin_tool,
    format_plugin_tool_name, parse_plugin_tool_name, sanitize_untrusted_plugin_description,
    load_run_plugin_context, PluginToolOutcome, PluginToolSnapshot, PluginToolSpec, SnapshotPluginTool,
    MAX_PLUGIN_DESCRIPTION_CHARS, PLUGIN_TOOL_PREFIX,
};
pub use remember::{
    execute_remember_tool, RememberToolContext, RememberToolInput, RememberToolOutput,
};
pub use request_capability::{
    execute_request_capability, execute_request_capability_json, request_capability_schema,
    RequestCapabilityArgs, RequestCapabilityOutcome, REQUEST_CAPABILITY_TOOL_NAME,
};
pub use retrieve::{
    execute_retrieve_tool, RetrieveToolContext, RetrieveToolInput, RetrieveToolOutput,
};
pub use spec::{
    active_tool_specs, active_tool_specs_for_run, active_tool_specs_with_flags,
    active_tool_specs_with_workspace, all_canonical_tool_specs,
     delegate_tool_spec, filter_tool_specs_for_role,
    response_tools, workspace_tool_specs, ActiveToolFlags, ToolSpec,
};
pub use specialist_roles::{
    SpecialistRoleProfile, OPERATIONS_SPECIALIST_ALLOWED_TOOLS, OPERATIONS_SPECIALIST_LIMITS,
    OPERATIONS_SPECIALIST_PROFILE, OPERATIONS_SPECIALIST_ROLE_TEMPLATE,
    RESEARCH_SCIENTIST_ALLOWED_TOOLS, RESEARCH_SCIENTIST_LIMITS, RESEARCH_SCIENTIST_PROFILE,
    RESEARCH_SCIENTIST_ROLE_TEMPLATE, SOFTWARE_ENGINEER_ALLOWED_TOOLS, SOFTWARE_ENGINEER_LIMITS,
    SOFTWARE_ENGINEER_PROFILE, SOFTWARE_ENGINEER_ROLE_TEMPLATE, SPECIALIST_ROLE_PROFILES,
};
pub use ssh_manager::{SshManager, DEFAULT_SSH_TIMEOUT_SECS, SSH_CANCELLED_REMOTE_NOTICE};
pub use ssh_trust::{
    build_trust_host_ask_request, request_trust_host_and_persist, HostKeyChallenge,
};
pub use workspace_edit::{
    execute_workspace_edit_file, workspace_edit_schema, WorkspaceEditArgs, WorkspaceEditOutput,
    WORKSPACE_EDIT_TOOL_NAME,
};
pub use workspace_search::{
    execute_workspace_glob, execute_workspace_grep, workspace_glob_schema, workspace_grep_schema,
    WorkspaceGlobArgs, WorkspaceGlobOutput, WorkspaceGrepArgs, WorkspaceGrepMatch,
    WorkspaceGrepOutput, DEFAULT_GLOB_MAX_RESULTS, DEFAULT_GREP_MAX_MATCHES, MAX_GLOB_RESULTS,
    MAX_GREP_CONTEXT_LINES, MAX_GREP_MATCHES, WORKSPACE_GLOB_TOOL_NAME, WORKSPACE_GREP_TOOL_NAME,
};
pub use computer_control::{capture_authorized_screenshot, ComputerCallContext, ComputerControl};
pub use computer_tools::{
    computer_act_schema, computer_observe_schema, computer_screenshot_schema, computer_tool_specs,
    execute_guarded_computer_action, is_computer_tool_name, list_permitted_computer_windows,
    snapshot_authorized_window,
    verify_computer_snapshot_after_capture, verify_computer_snapshot_result_privacy,
    verify_computer_target_privacy, COMPUTER_ACT_TOOL_NAME, COMPUTER_OBSERVE_TOOL_NAME,
    COMPUTER_SCREENSHOT_TOOL_NAME,
};
pub use workspace_tools::{
    execute_workspace_read_file, execute_workspace_terminal_exec, execute_workspace_write_file,
    workspace_read_schema, workspace_terminal_schema, workspace_write_schema, WorkspaceReadArgs,
    WorkspaceReadOutput, WorkspaceTerminalArgs, WorkspaceToolContext, WorkspaceWriteArgs,
    WorkspaceWriteOutput, WORKSPACE_READ_TOOL_NAME, WORKSPACE_TERMINAL_TOOL_NAME,
    WORKSPACE_WRITE_TOOL_NAME,
};
