import type {
  BackgroundTaskInfo,
  CommitMessageDraft,
  Conversation,
  FanoutSessionView,
  GitCheckpoint,
  PermissionMode,
  StructuredDiff,
  TerminalExecRequest,
  TerminalExecResult,
  WorkflowStage,
  WorkflowState,
  WorkspaceHookSummary,
  WorkspaceStatus,
  BrowseLocalDirsResult,
  WorkspaceFileContent,
  WorkspaceFileEntry,
  WorkspaceEntryOp,
} from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export function createWorkspaceTransport(callCommand: CommandInvoker) {
  return {
    browseLocalDirectories(path: string | null = null): Promise<BrowseLocalDirsResult> {
      return callCommand({ cmd: "browse_local_directories", args: { path } });
    },
    pickNativeFolder(): Promise<string | null> {
      return callCommand({ cmd: "pick_native_folder" });
    },
    listWorkspaceEntries(conversationId: string, relDir: string): Promise<WorkspaceFileEntry[]> {
      return callCommand({ cmd: "list_workspace_entries", args: { conversationId, relDir } });
    },
    readWorkspaceFile(conversationId: string, relPath: string): Promise<WorkspaceFileContent> {
      return callCommand({ cmd: "read_workspace_file", args: { conversationId, relPath } });
    },
    writeWorkspaceFile(conversationId: string, relPath: string, content: string, expectedRevision: string | null): Promise<WorkspaceFileContent> {
      return callCommand({ cmd: "write_workspace_file", args: { conversationId, relPath, content, expectedRevision } });
    },
    mutateWorkspaceEntry(conversationId: string, op: WorkspaceEntryOp, relPath: string, targetRelPath: string | null, confirmRecursive: boolean): Promise<boolean> {
      return callCommand({ cmd: "mutate_workspace_entry", args: { conversationId, op, relPath, targetRelPath, confirmRecursive } });
    },
    initWorkspaceGit(conversationId: string): Promise<WorkspaceStatus> {
      return callCommand({ cmd: "init_workspace_git", args: { conversationId } });
    },
    createWorkspace(conversationId: string, name: string | null = null): Promise<WorkspaceStatus> {
      return callCommand({ cmd: "create_workspace", args: { conversationId, name } });
    },
    revealWorkspace(conversationId: string): Promise<boolean> {
      return callCommand({ cmd: "reveal_workspace", args: { conversationId } });
    },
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

    async getStructuredDiff(
      conversationId: string,
      scope?: "this_turn" | "conversation" | null,
      checkpointId?: string | null,
    ): Promise<StructuredDiff> {
      return callCommand<StructuredDiff>({
        cmd: "get_structured_diff",
        args: {
          conversationId,
          scope: scope ?? null,
          checkpointId: checkpointId ?? null,
        },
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
      truncateConversation?: boolean,
    ): Promise<string> {
      return callCommand<string>({
        cmd: "rollback_checkpoint",
        args: {
          conversationId,
          checkpointId,
          truncateConversation: truncateConversation ?? null,
        },
      });
    },

    async revertCheckpointFile(
      conversationId: string,
      checkpointId: string,
      filePath: string,
    ): Promise<string> {
      return callCommand<string>({
        cmd: "revert_checkpoint_file",
        args: { conversationId, checkpointId, filePath },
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

    async generateCommitMessage(
      conversationId: string,
      files: string[] = [],
    ): Promise<CommitMessageDraft> {
      return callCommand<CommitMessageDraft>({
        cmd: "generate_commit_message",
        args: { conversationId, files },
      });
    },

    async generateBranchName(
      userMessage: string,
      options?: { conversationId?: string | null; namingMode?: string | null },
    ): Promise<string> {
      return callCommand<string>({
        cmd: "generate_branch_name",
        args: {
          conversationId: options?.conversationId ?? null,
          userMessage,
          namingMode: options?.namingMode ?? null,
        },
      });
    },

    async commitWorkspaceChanges(params: {
      conversationId: string;
      subject: string;
      body?: string;
      files: string[];
    }): Promise<string> {
      return callCommand<string>({
        cmd: "commit_workspace_changes",
        args: {
          conversationId: params.conversationId,
          subject: params.subject,
          body: params.body ?? "",
          files: params.files,
        },
      });
    },

    async pushWorkspaceBranch(
      conversationId: string,
      options?: { remote?: string | null; branch?: string | null },
    ): Promise<string> {
      return callCommand<string>({
        cmd: "push_workspace_branch",
        args: {
          conversationId,
          remote: options?.remote ?? null,
          branch: options?.branch ?? null,
        },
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
