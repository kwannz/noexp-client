import type {
  BackgroundTaskInfo,
  CommitMessageDraft,
  Conversation,
  FanoutSessionView,
  GitCheckpoint,
  StructuredDiff,
  TerminalExecResult,
  WorkflowState,
  WorkspaceHookSummary,
  WorkspaceStatus,
  BrowseLocalDirsResult,
  WorkspaceFileContent,
  WorkspaceFileEntry,
  WorkspaceBinding,
} from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
  CommandParams,
} from "@/core/transport/types";

export function createWorkspaceTransport(callCommand: CommandInvoker) {
  return {
    browseLocalDirectories(
      path: Args<"browse_local_directories">["path"] = null,
    ): Promise<BrowseLocalDirsResult> {
      return callCommand({ cmd: "browse_local_directories", args: { path } });
    },
    pickNativeFolder(): Promise<string | null> {
      return callCommand({ cmd: "pick_native_folder" });
    },
    listWorkspaceEntries(
      conversationId: Args<"list_workspace_entries">["conversationId"],
      relDir: Args<"list_workspace_entries">["relDir"],
      committed: Args<"list_workspace_entries">["committed"] = null,
    ): Promise<WorkspaceFileEntry[]> {
      return callCommand({ cmd: "list_workspace_entries", args: { conversationId, relDir, committed } });
    },
    readWorkspaceFile(
      conversationId: Args<"read_workspace_file">["conversationId"],
      relPath: Args<"read_workspace_file">["relPath"],
      committed: Args<"read_workspace_file">["committed"] = null,
    ): Promise<WorkspaceFileContent> {
      return callCommand({ cmd: "read_workspace_file", args: { conversationId, relPath, committed } });
    },
    writeWorkspaceFile(
      conversationId: Args<"write_workspace_file">["conversationId"],
      relPath: Args<"write_workspace_file">["relPath"],
      content: Args<"write_workspace_file">["content"],
      expectedRevision: Args<"write_workspace_file">["expectedRevision"],
    ): Promise<WorkspaceFileContent> {
      return callCommand({ cmd: "write_workspace_file", args: { conversationId, relPath, content, expectedRevision } });
    },
    mutateWorkspaceEntry(
      conversationId: Args<"mutate_workspace_entry">["conversationId"],
      op: Args<"mutate_workspace_entry">["op"],
      relPath: Args<"mutate_workspace_entry">["relPath"],
      targetRelPath: Args<"mutate_workspace_entry">["targetRelPath"],
      confirmRecursive: Args<"mutate_workspace_entry">["confirmRecursive"],
    ): Promise<boolean> {
      return callCommand({ cmd: "mutate_workspace_entry", args: { conversationId, op, relPath, targetRelPath, confirmRecursive } });
    },
    initWorkspaceGit(
      conversationId: Args<"init_workspace_git">["conversationId"],
    ): Promise<WorkspaceStatus> {
      return callCommand({ cmd: "init_workspace_git", args: { conversationId } });
    },
    createWorkspace(
      conversationId: Args<"create_workspace">["conversationId"],
      name: Args<"create_workspace">["name"] = null,
    ): Promise<WorkspaceStatus> {
      return callCommand({ cmd: "create_workspace", args: { conversationId, name } });
    },
    revealWorkspace(conversationId: Args<"reveal_workspace">["conversationId"]): Promise<boolean> {
      return callCommand({ cmd: "reveal_workspace", args: { conversationId } });
    },
    async bindWorkspace(
      conversationId: Args<"bind_workspace">["conversationId"],
      workspaceRoot: Args<"bind_workspace">["workspaceRoot"],
    ): Promise<WorkspaceBinding> {
      return callCommand<WorkspaceBinding>({
        cmd: "bind_workspace",
        args: { conversationId, workspaceRoot },
      });
    },

    async getWorkspaceStatus(
      conversationId: Args<"get_workspace_status">["conversationId"],
    ): Promise<WorkspaceStatus> {
      return callCommand<WorkspaceStatus>({
        cmd: "get_workspace_status",
        args: { conversationId },
      });
    },

    async createGitWorktree(
      conversationId: Args<"create_git_worktree">["conversationId"],
      branchName: Args<"create_git_worktree">["branchName"],
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "create_git_worktree",
        args: { conversationId, branchName },
      });
    },

    async getGitDiff(conversationId: Args<"get_git_diff">["conversationId"]): Promise<string> {
      return callCommand<string>({
        cmd: "get_git_diff",
        args: { conversationId },
      });
    },

    async getStructuredDiff(
      conversationId: Args<"get_structured_diff">["conversationId"],
      scope?: "this_turn" | "conversation" | null,
      checkpointId?: Args<"get_structured_diff">["checkpointId"],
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
      conversationId: Args<"create_checkpoint">["conversationId"],
      label: Args<"create_checkpoint">["label"],
    ): Promise<GitCheckpoint> {
      return callCommand<GitCheckpoint>({
        cmd: "create_checkpoint",
        args: { conversationId, label },
      });
    },

    async rollbackCheckpoint(
      conversationId: Args<"rollback_checkpoint">["conversationId"],
      checkpointId: Args<"rollback_checkpoint">["checkpointId"],
      truncateConversation?: Args<"rollback_checkpoint">["truncateConversation"],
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
      conversationId: Args<"revert_checkpoint_file">["conversationId"],
      checkpointId: Args<"revert_checkpoint_file">["checkpointId"],
      filePath: Args<"revert_checkpoint_file">["filePath"],
    ): Promise<string> {
      return callCommand<string>({
        cmd: "revert_checkpoint_file",
        args: { conversationId, checkpointId, filePath },
      });
    },

    async setConversationPermission(
      conversationId: Args<"set_conversation_permission">["conversationId"],
      mode: Args<"set_conversation_permission">["mode"],
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "set_conversation_permission",
        args: { conversationId, mode },
      });
    },

    async executeTerminalCommand(
      req: Args<"execute_terminal_command">["req"],
    ): Promise<TerminalExecResult> {
      return callCommand<TerminalExecResult>({
        cmd: "execute_terminal_command",
        args: { req },
      });
    },

    async cancelTerminalCommand(
      execId: Args<"cancel_terminal_command">["execId"],
    ): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "cancel_terminal_command",
        args: { execId },
      });
    },

    async getWorkflowState(
      conversationId: Args<"get_workflow_state">["conversationId"],
    ): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "get_workflow_state",
        args: { conversationId },
      });
    },

    async saveWorkflowPlan(state: Args<"save_workflow_plan">["state"]): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "save_workflow_plan",
        args: { state },
      });
    },

    async approveWorkflowPlan(
      conversationId: Args<"approve_workflow_plan">["conversationId"],
    ): Promise<WorkflowState> {
      return callCommand<WorkflowState>({
        cmd: "approve_workflow_plan",
        args: { conversationId },
      });
    },

    async advanceWorkflowStage(
      conversationId: Args<"advance_workflow_stage">["conversationId"],
      stage: Args<"advance_workflow_stage">["stage"],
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

    async cancelBackgroundTask(taskId: Args<"cancel_background_task">["taskId"]): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "cancel_background_task",
        args: { taskId },
      });
    },

    async listWorkspaceHooks(
      conversationId: Args<"list_workspace_hooks">["conversationId"],
    ): Promise<WorkspaceHookSummary[]> {
      return callCommand<WorkspaceHookSummary[]>({
        cmd: "list_workspace_hooks",
        args: { conversationId },
      });
    },

    async approveWorkspaceHooks(
      conversationId: Args<"approve_workspace_hooks">["conversationId"],
      configSha256: Args<"approve_workspace_hooks">["configSha256"],
    ): Promise<WorkspaceHookSummary[]> {
      return callCommand<WorkspaceHookSummary[]>({
        cmd: "approve_workspace_hooks",
        args: { conversationId, configSha256 },
      });
    },

    async generateCommitMessage(
      conversationId: Args<"generate_commit_message">["conversationId"],
      files: Args<"generate_commit_message">["files"] = [],
    ): Promise<CommitMessageDraft> {
      return callCommand<CommitMessageDraft>({
        cmd: "generate_commit_message",
        args: { conversationId, files },
      });
    },

    async generateBranchName(
      userMessage: Args<"generate_branch_name">["userMessage"],
      options?: Pick<Args<"generate_branch_name">, "conversationId" | "namingMode">,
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

    async commitWorkspaceChanges(
      params: CommandParams<"commit_workspace_changes", "body">,
    ): Promise<string> {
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
      conversationId: Args<"push_workspace_branch">["conversationId"],
      options?: Pick<Args<"push_workspace_branch">, "remote" | "branch">,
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
      conversationId: Args<"start_prompt_fanout">["conversationId"],
      prompt: Args<"start_prompt_fanout">["prompt"],
      targets: Args<"start_prompt_fanout">["targets"],
    ): Promise<FanoutSessionView> {
      return callCommand<FanoutSessionView>({
        cmd: "start_prompt_fanout",
        args: { conversationId, prompt, targets },
      });
    },

    async getFanoutSession(params: Args<"get_fanout_session">): Promise<FanoutSessionView | null> {
      return callCommand<FanoutSessionView | null>({
        cmd: "get_fanout_session",
        args: {
          sessionId: params.sessionId ?? null,
          conversationId: params.conversationId ?? null,
        },
      });
    },

    async mergeFanoutBranch(
      sessionId: Args<"merge_fanout_branch">["sessionId"],
      branchId: Args<"merge_fanout_branch">["branchId"],
    ): Promise<FanoutSessionView> {
      return callCommand<FanoutSessionView>({
        cmd: "merge_fanout_branch",
        args: { sessionId, branchId },
      });
    },

    async discardFanout(
      sessionId: Args<"discard_fanout">["sessionId"],
    ): Promise<FanoutSessionView> {
      return callCommand<FanoutSessionView>({
        cmd: "discard_fanout",
        args: { sessionId },
      });
    },
  };
}
