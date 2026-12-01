import type {
  BackgroundTaskInfo,
  Conversation,
  FanoutSessionView,
  GitCheckpoint,
  PermissionMode,
  TerminalExecRequest,
  TerminalExecResult,
  WorkflowStage,
  WorkflowState,
  WorkspaceHookSummary,
  WorkspaceStatus,
} from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export function createWorkspaceTransport(callCommand: CommandInvoker) {
  return {
    async bindWorkspace(
      conversationId: string,
      workspaceRoot: string | null,
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "bind_workspace",
        args: { conversationId, workspaceRoot },
      });
    },

    async getWorkspaceStatus(conversationId: string): Promise<WorkspaceStatus> {
      return callCommand<WorkspaceStatus>({
        cmd: "get_workspace_status",
        args: { conversationId },
      });
    },

    async createGitWorktree(
      conversationId: string,
      branchName: string,
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "create_git_worktree",
        args: { conversationId, branchName },
      });
    },

    async getGitDiff(conversationId: string): Promise<string> {
      return callCommand<string>({
        cmd: "get_git_diff",
        args: { conversationId },
      });
    },

    async createCheckpoint(
      conversationId: string,
      label: string,
    ): Promise<GitCheckpoint> {
      return callCommand<GitCheckpoint>({
        cmd: "create_checkpoint",
        args: { conversationId, label },
      });
    },

    async rollbackCheckpoint(
      conversationId: string,
      checkpointId: string,
    ): Promise<string> {
      return callCommand<string>({
        cmd: "rollback_checkpoint",
        args: { conversationId, checkpointId },
      });
    },

    async setConversationPermission(
      conversationId: string,
      mode: PermissionMode,
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "set_conversation_permission",
        args: { conversationId, mode },
      });
    },

    async executeTerminalCommand(
      req: TerminalExecRequest,
    ): Promise<TerminalExecResult> {
      return callCommand<TerminalExecResult>({
        cmd: "execute_terminal_command",
        args: { req },
      });
    },

    async cancelTerminalCommand(execId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "cancel_terminal_command",
        args: { execId },
      });
    },

    async getWorkflowState(conversationId: string): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "get_workflow_state",
        args: { conversationId },
      });
    },

    async saveWorkflowPlan(state: WorkflowState): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "save_workflow_plan",
        args: { state },
      });
    },

    async approveWorkflowPlan(conversationId: string): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "approve_workflow_plan",
        args: { conversationId },
      });
    },

    async advanceWorkflowStage(
      conversationId: string,
      stage: WorkflowStage,
    ): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "advance_workflow_stage",
        args: { conversationId, stage },
      });
    },

    async listBackgroundTasks(): Promise<BackgroundTaskInfo[]> {
      return callCommand<BackgroundTaskInfo[]>({
        cmd: "list_background_tasks",
      });
    },

    async cancelBackgroundTask(taskId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "cancel_background_task",
        args: { taskId },
      });
    },

    async listWorkspaceHooks(
      conversationId: string,
    ): Promise<WorkspaceHookSummary[]> {
      return callCommand<WorkspaceHookSummary[]>({
        cmd: "list_workspace_hooks",
        args: { conversationId },
      });
    },

    async approveWorkspaceHooks(
      conversationId: string,
      configSha256: string,
    ): Promise<WorkspaceHookSummary[]> {
      return callCommand<WorkspaceHookSummary[]>({
        cmd: "approve_workspace_hooks",
        args: { conversationId, configSha256 },
      });
    },

    async startPromptFanout(
      conversationId: string,
      prompt: string,
      targets: string[],
    ): Promise<FanoutSessionView> {
      return callCommand<FanoutSessionView>({
        cmd: "start_prompt_fanout",
        args: { conversationId, prompt, targets },
      });
    },

    async getFanoutSession(params: {
      sessionId?: string | null;
      conversationId?: string | null;
    }): Promise<FanoutSessionView | null> {
      return callCommand<FanoutSessionView | null>({
        cmd: "get_fanout_session",
        args: {
          sessionId: params.sessionId ?? null,
          conversationId: params.conversationId ?? null,
        },
      });
    },

    async mergeFanoutBranch(
      sessionId: string,
      branchId: string,
    ): Promise<FanoutSessionView> {
      return callCommand<FanoutSessionView>({
        cmd: "merge_fanout_branch",
        args: { sessionId, branchId },
      });
    },

    async discardFanout(sessionId: string): Promise<FanoutSessionView> {
      return callCommand<FanoutSessionView>({
        cmd: "discard_fanout",
        args: { sessionId },
      });
    },
  };
}
