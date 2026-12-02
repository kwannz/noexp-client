//! The one tool registry (CORE-02): every built-in tool name maps to a single descriptor that
//! carries its model-facing spec, its permission class, how far its output can be trusted, and
//! which executor runs it. The main run and delegated sub-runs both dispatch through this table
//! (`run::tool_dispatch`), and every other module asks the registry instead of comparing names.
//!
//! Tool-name string literals live only in this file (`pnpm check` rule 19). Plugin tools are not
//! listed here: their names are dynamic and carry the `plugin.` prefix.

use crate::tools::computer_tools::{
    computer_act_tool_spec, computer_observe_tool_spec, computer_screenshot_tool_spec,
};
use crate::tools::plan_tools::{submit_plan_tool_spec, update_plan_step_tool_spec};
use crate::tools::spec::{
    delegate_tool_spec, ego_browser_run_tool_spec, fetch_ref_tool_spec, load_skill_tool_spec,
    remember_tool_spec, request_capability_tool_spec, retrieve_tool_spec, ssh_exec_tool_spec,
    workspace_edit_tool_spec, workspace_glob_tool_spec, workspace_grep_tool_spec,
    workspace_read_tool_spec, workspace_terminal_tool_spec, workspace_write_tool_spec,
    ActiveToolFlags, ToolSpec,
};

pub(crate) const EGO_BROWSER_RUN_TOOL_NAME: &str = "ego_browser_run";
pub(crate) const SSH_EXEC_TOOL_NAME: &str = "ssh_exec";
pub(crate) const FETCH_REF_TOOL_NAME: &str = "fetch_ref";
pub(crate) const RETRIEVE_TOOL_NAME: &str = "retrieve";
pub(crate) const REMEMBER_TOOL_NAME: &str = "remember";
pub const REQUEST_CAPABILITY_TOOL_NAME: &str = "request_capability";
pub const DELEGATE_TOOL_NAME: &str = "delegate";
pub(crate) const LOAD_SKILL_TOOL_NAME: &str = "load_skill";
pub const SUBMIT_PLAN_TOOL_NAME: &str = "submit_plan";
pub const UPDATE_PLAN_STEP_TOOL_NAME: &str = "update_plan_step";
pub const WORKSPACE_READ_TOOL_NAME: &str = "workspace_read_file";
pub const WORKSPACE_GLOB_TOOL_NAME: &str = "workspace_glob";
pub const WORKSPACE_GREP_TOOL_NAME: &str = "workspace_grep";
pub const WORKSPACE_EDIT_TOOL_NAME: &str = "workspace_edit_file";
pub const WORKSPACE_WRITE_TOOL_NAME: &str = "workspace_write_file";
pub const WORKSPACE_TERMINAL_TOOL_NAME: &str = "workspace_terminal_exec";
pub const COMPUTER_OBSERVE_TOOL_NAME: &str = "computer_observe";
pub const COMPUTER_ACT_TOOL_NAME: &str = "computer_act";
pub const COMPUTER_SCREENSHOT_TOOL_NAME: &str = "computer_screenshot";

/// The tools whose `path` a compaction summary lists as read or modified (pi `read`, `write`,
/// `edit`; CTX-SUM-01).
pub(crate) const SUMMARY_FILE_TOOLS: crate::context::FileTools = crate::context::FileTools {
    read: WORKSPACE_READ_TOOL_NAME,
    write: WORKSPACE_WRITE_TOOL_NAME,
    edit: WORKSPACE_EDIT_TOOL_NAME,
};

/// What a tool is allowed to touch. Runtime policy (permission mode, guardrails, approvals) still
/// decides each call; the class is what the run uses to plan around the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolPermission {
    /// Reads stored outputs, memory, skills or workspace files and changes nothing.
    Read,
    /// Drives the conversation's browser space (reads pages; clicks and fills need the mode).
    Browse,
    /// Runs a command on a user-configured SSH host.
    RemoteExec,
    /// Writes durable memory.
    MemoryWrite,
    /// Changes workspace files.
    FileWrite,
    /// Runs a command in the local workspace.
    LocalExec,
    /// Records or advances the conversation's plan.
    PlanState,
    /// Observes or operates the desktop.
    Desktop,
    /// Widens the run's own authority (a child run, a new capability); never given to child runs.
    Escalation,
}

/// How far a tool's output can be trusted when it comes back into the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolOutputTrust {
    Trusted,
    /// Content from pages, hosts, stored outputs, repository files or the desktop.
    Untrusted,
    /// A child run's report: recorded as untrusted, though the tool itself only delegates.
    ChildRun,
}

/// The workspace operation a `workspace_*` tool performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkspaceOp {
    Read,
    Glob,
    Grep,
    Edit,
    Write,
    Terminal,
}

/// Tools that run inside a `ToolExecContext` (browser, SSH, stored outputs, memory, capability).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContextTool {
    Browser,
    Ssh,
    FetchRef,
    Retrieve,
    Remember,
    RequestCapability,
}

/// Which executor runs the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolExecutor {
    Context(ContextTool),
    Delegate,
    LoadSkill,
    Plan,
    Computer,
    Workspace(WorkspaceOp),
}

pub(crate) struct ToolDescriptor {
    pub(crate) name: &'static str,
    build_spec: fn(&ActiveToolFlags) -> ToolSpec,
    pub(crate) permission: ToolPermission,
    pub(crate) output: ToolOutputTrust,
    pub(crate) exec: ToolExecutor,
}

impl ToolDescriptor {
    /// The model-facing declaration. Only `request_capability` reads the flags (its schema lists
    /// the desktop only when the desktop can be requested).
    pub(crate) fn spec(&self, flags: &ActiveToolFlags) -> ToolSpec {
        (self.build_spec)(flags)
    }

    /// True for tools that change the workspace: file writes, edits and terminal commands.
    pub(crate) fn mutates_workspace(&self) -> bool {
        matches!(
            self.permission,
            ToolPermission::FileWrite | ToolPermission::LocalExec
        )
    }

    /// Whether a delegated child run may call the tool. Escalation tools never; skills, the plan
    /// and the desktop belong to the conversation's main run and have no child-run executor.
    pub(crate) fn child_runs_may_call(&self) -> bool {
        self.permission != ToolPermission::Escalation
            && !matches!(
                self.exec,
                ToolExecutor::LoadSkill | ToolExecutor::Plan | ToolExecutor::Computer
            )
    }
}

const fn tool(
    name: &'static str,
    build_spec: fn(&ActiveToolFlags) -> ToolSpec,
    permission: ToolPermission,
    output: ToolOutputTrust,
    exec: ToolExecutor,
) -> ToolDescriptor {
    ToolDescriptor {
        name,
        build_spec,
        permission,
        output,
        exec,
    }
}

use ToolOutputTrust::{ChildRun, Trusted, Untrusted};
use ToolPermission as P;

pub(crate) static EGO_BROWSER_RUN: ToolDescriptor = tool(
    EGO_BROWSER_RUN_TOOL_NAME,
    ego_browser_run_tool_spec,
    P::Browse,
    Untrusted,
    ToolExecutor::Context(ContextTool::Browser),
);
pub(crate) static SSH_EXEC: ToolDescriptor = tool(
    SSH_EXEC_TOOL_NAME,
    ssh_exec_tool_spec,
    P::RemoteExec,
    Untrusted,
    ToolExecutor::Context(ContextTool::Ssh),
);
pub(crate) static FETCH_REF: ToolDescriptor = tool(
    FETCH_REF_TOOL_NAME,
    fetch_ref_tool_spec,
    P::Read,
    Untrusted,
    ToolExecutor::Context(ContextTool::FetchRef),
);
pub(crate) static RETRIEVE: ToolDescriptor = tool(
    RETRIEVE_TOOL_NAME,
    retrieve_tool_spec,
    P::Read,
    Trusted,
    ToolExecutor::Context(ContextTool::Retrieve),
);
pub(crate) static REMEMBER: ToolDescriptor = tool(
    REMEMBER_TOOL_NAME,
    remember_tool_spec,
    P::MemoryWrite,
    Trusted,
    ToolExecutor::Context(ContextTool::Remember),
);
pub(crate) static REQUEST_CAPABILITY: ToolDescriptor = tool(
    REQUEST_CAPABILITY_TOOL_NAME,
    request_capability_tool_spec,
    P::Escalation,
    Trusted,
    ToolExecutor::Context(ContextTool::RequestCapability),
);
pub(crate) static DELEGATE: ToolDescriptor = tool(
    DELEGATE_TOOL_NAME,
    delegate_tool_spec,
    P::Escalation,
    ChildRun,
    ToolExecutor::Delegate,
);
pub(crate) static LOAD_SKILL: ToolDescriptor = tool(
    LOAD_SKILL_TOOL_NAME,
    load_skill_tool_spec,
    P::Read,
    Untrusted,
    ToolExecutor::LoadSkill,
);
pub(crate) static SUBMIT_PLAN: ToolDescriptor = tool(
    SUBMIT_PLAN_TOOL_NAME,
    submit_plan_tool_spec,
    P::PlanState,
    Trusted,
    ToolExecutor::Plan,
);
pub(crate) static UPDATE_PLAN_STEP: ToolDescriptor = tool(
    UPDATE_PLAN_STEP_TOOL_NAME,
    update_plan_step_tool_spec,
    P::PlanState,
    Trusted,
    ToolExecutor::Plan,
);
pub(crate) static WORKSPACE_READ: ToolDescriptor = tool(
    WORKSPACE_READ_TOOL_NAME,
    workspace_read_tool_spec,
    P::Read,
    Untrusted,
    ToolExecutor::Workspace(WorkspaceOp::Read),
);
pub(crate) static WORKSPACE_GLOB: ToolDescriptor = tool(
    WORKSPACE_GLOB_TOOL_NAME,
    workspace_glob_tool_spec,
    P::Read,
    Untrusted,
    ToolExecutor::Workspace(WorkspaceOp::Glob),
);
pub(crate) static WORKSPACE_GREP: ToolDescriptor = tool(
    WORKSPACE_GREP_TOOL_NAME,
    workspace_grep_tool_spec,
    P::Read,
    Untrusted,
    ToolExecutor::Workspace(WorkspaceOp::Grep),
);
pub(crate) static WORKSPACE_EDIT: ToolDescriptor = tool(
    WORKSPACE_EDIT_TOOL_NAME,
    workspace_edit_tool_spec,
    P::FileWrite,
    Trusted,
    ToolExecutor::Workspace(WorkspaceOp::Edit),
);
pub(crate) static WORKSPACE_WRITE: ToolDescriptor = tool(
    WORKSPACE_WRITE_TOOL_NAME,
    workspace_write_tool_spec,
    P::FileWrite,
    Trusted,
    ToolExecutor::Workspace(WorkspaceOp::Write),
);
pub(crate) static WORKSPACE_TERMINAL: ToolDescriptor = tool(
    WORKSPACE_TERMINAL_TOOL_NAME,
    workspace_terminal_tool_spec,
    P::LocalExec,
    Untrusted,
    ToolExecutor::Workspace(WorkspaceOp::Terminal),
);
pub(crate) static COMPUTER_OBSERVE: ToolDescriptor = tool(
    COMPUTER_OBSERVE_TOOL_NAME,
    computer_observe_tool_spec,
    P::Desktop,
    Untrusted,
    ToolExecutor::Computer,
);
pub(crate) static COMPUTER_ACT: ToolDescriptor = tool(
    COMPUTER_ACT_TOOL_NAME,
    computer_act_tool_spec,
    P::Desktop,
    Untrusted,
    ToolExecutor::Computer,
);
pub(crate) static COMPUTER_SCREENSHOT: ToolDescriptor = tool(
    COMPUTER_SCREENSHOT_TOOL_NAME,
    computer_screenshot_tool_spec,
    P::Desktop,
    Untrusted,
    ToolExecutor::Computer,
);

/// The workspace tools in the order they are offered to the model.
pub(crate) static WORKSPACE_TOOLS: [&ToolDescriptor; 6] = [
    &WORKSPACE_READ,
    &WORKSPACE_GLOB,
    &WORKSPACE_GREP,
    &WORKSPACE_EDIT,
    &WORKSPACE_WRITE,
    &WORKSPACE_TERMINAL,
];

/// The desktop tools in the order they are offered to the model.
pub(crate) static COMPUTER_TOOLS: [&ToolDescriptor; 3] =
    [&COMPUTER_OBSERVE, &COMPUTER_ACT, &COMPUTER_SCREENSHOT];

static REGISTRY: [&ToolDescriptor; 19] = [
    &EGO_BROWSER_RUN,
    &SSH_EXEC,
    &FETCH_REF,
    &RETRIEVE,
    &REMEMBER,
    &REQUEST_CAPABILITY,
    &DELEGATE,
    &LOAD_SKILL,
    &SUBMIT_PLAN,
    &UPDATE_PLAN_STEP,
    &WORKSPACE_READ,
    &WORKSPACE_GLOB,
    &WORKSPACE_GREP,
    &WORKSPACE_EDIT,
    &WORKSPACE_WRITE,
    &WORKSPACE_TERMINAL,
    &COMPUTER_OBSERVE,
    &COMPUTER_ACT,
    &COMPUTER_SCREENSHOT,
];

/// The descriptor for a built-in tool name; `None` for plugin and unknown names.
pub(crate) fn lookup(name: &str) -> Option<&'static ToolDescriptor> {
    REGISTRY.iter().copied().find(|d| d.name == name)
}

#[cfg(test)]
#[path = "tests/registry.rs"]
mod tests;
