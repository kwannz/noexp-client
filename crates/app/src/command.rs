//! The IPC command contract shared by the desktop (Tauri) and HTTP shells. It lives in `app`
//! because only `app` dispatches it and only `app`'s shells (`desktop`, `server`) send it (ADR-012).
use kernel::*;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Unified command table shared identically by both `desktop` (Tauri) and `server` (HTTP) shells.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "cmd", content = "args", rename_all = "snake_case")]
#[serde(deny_unknown_fields)]
pub enum Command {
    GetConfig,
    SaveConfig {
        config: GlobalConfig,
    },
    ListModels,
    SyncGatewayModels,
    TestGatewayConnection {
        config: GlobalConfig,
    },
    ListSkills,
    ListConversations {
        query: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CreateConversation {
        title: Option<String>,
        active_model: Option<String>,
        skill_id: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        workspace_root: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    RenameConversation {
        conversation_id: String,
        title: String,
    },
    #[serde(rename_all = "camelCase")]
    UpdateConversationModel {
        conversation_id: String,
        model: String,
    },
    #[serde(rename_all = "camelCase")]
    UpdateConversationSkill {
        conversation_id: String,
        skill_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CompactConversation {
        conversation_id: String,
        /// `/compact [instructions]`: extra focus for the summary (pi `customInstructions`).
        #[serde(default)]
        #[ts(optional = nullable)]
        instructions: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CancelCompaction {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    DeleteConversation {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    GetConversationTree {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    SaveConversationDraft {
        conversation_id: String,
        text: String,
        expected_revision: u32,
    },
    #[serde(rename_all = "camelCase")]
    SwitchBranch {
        conversation_id: String,
        parent_id: String,
        child_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ForkConversation {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        from_message_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SetMessageMuted {
        conversation_id: String,
        message_id: String,
        muted: bool,
    },
    #[serde(rename_all = "camelCase")]
    GetTokenBudget {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListCompactionSegments {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    RestoreCompactedSegment {
        conversation_id: String,
        segment_id: String,
    },
    #[serde(rename_all = "camelCase")]
    FetchStoredOutput {
        ref_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        conversation_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    EnhancePrompt {
        raw_prompt: String,
        skill_id: Option<String>,
        model_id: Option<String>,
    },
    SendMessage {
        req: SendMessageRequest,
    },
    RetryMessageWithModel {
        req: RetryMessageRequest,
    },
    #[serde(rename_all = "camelCase")]
    CancelRun {
        run_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListGroupBots {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    SaveGroupBots {
        conversation_id: String,
        bots: Vec<GroupBot>,
    },
    SendGroupMessage {
        req: GroupMessageRequest,
    },
    #[serde(rename_all = "camelCase")]
    CancelGroupRound {
        round_id: String,
    },
    ListBrowserSpaces,
    #[serde(rename_all = "camelCase")]
    AllocateBrowserSpace {
        conversation_id: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        profile_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ReleaseBrowserSpace {
        space_id: String,
    },
    #[serde(rename_all = "camelCase")]
    PickBrowserElement {
        space_id: String,
    },
    ExecuteBrowserScript {
        req: BrowserExecRequest,
    },
    #[serde(rename_all = "camelCase")]
    ResolveAsk {
        request_id: String,
        approved: bool,
        note: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        decision: Option<AskDecision>,
    },
    ListPendingAsks,
    ListSshConfigAliases,
    ListSshProfiles,
    SaveSshProfile {
        profile: SshHostConfig,
    },
    #[serde(rename_all = "camelCase")]
    DeleteSshProfile {
        profile_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ConnectSshProfile {
        profile_id: String,
        read_only_mode: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    DisconnectSshProfile {
        profile_id: String,
    },
    #[serde(rename_all = "camelCase")]
    AddSshPortForward {
        profile_id: String,
        local_port: u16,
        remote_port: u16,
    },
    #[serde(rename_all = "camelCase")]
    CancelSshPortForward {
        profile_id: String,
        local_port: u16,
        remote_port: u16,
    },
    ExecuteSshCommand {
        req: SshExecRequest,
    },
    #[serde(rename_all = "camelCase")]
    BindConversationSsh {
        conversation_id: String,
        profile_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SetSshRemoteDir {
        profile_id: String,
        remote_dir: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ListSshRemoteDir {
        profile_id: String,
        path: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ReadSshRemoteFile {
        profile_id: String,
        path: String,
    },
    #[serde(rename_all = "camelCase")]
    GetRunTrace {
        run_id: Option<String>,
        conversation_id: Option<String>,
        limit: Option<u32>,
    },
    ReportClientLog {
        entry: ClientLogEntry,
    },
    // Stage 5: Memory Palace, Browser Profiles/Site Permissions/Cancel & Capabilities
    ListPalaces,
    SavePalace {
        palace: PalaceConfig,
    },
    #[serde(rename_all = "camelCase")]
    DeletePalace {
        palace_id: String,
    },
    #[serde(rename_all = "camelCase")]
    MountPalaces {
        conversation_id: String,
        palace_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    ListMountedPalaces {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListMemories {
        palace_id: String,
        room: Option<String>,
        query: Option<String>,
        limit: Option<u32>,
    },
    #[serde(rename_all = "camelCase")]
    RememberEntry {
        palace_id: String,
        room: String,
        content: String,
        conversation_id: Option<String>,
        message_id: Option<String>,
        #[serde(default)]
        source: MemorySource,
    },
    #[serde(rename_all = "camelCase")]
    DeleteMemory {
        palace_id: String,
        entry_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ExportPalace {
        palace_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ImportPalace {
        palace_id: String,
        entries: Vec<MemoryEntry>,
    },
    #[serde(rename_all = "camelCase")]
    RebuildPalaceIndex {
        palace_id: String,
    },
    ListBrowserProfiles,
    #[serde(rename_all = "camelCase")]
    CancelBrowserExec {
        space_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListSitePermissions {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    RevokeSitePermission {
        conversation_id: String,
        origin: String,
    },
    #[serde(rename_all = "camelCase")]
    ListConversationCapabilities {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    RevokeConversationCapability {
        conversation_id: String,
        capability: CapabilityKind,
    },
    // Stage 7: MCP Plugins (6.9), Rules/Roles (6.10), Telemetry (7.3), Diagnose (7.6)
    ListPlugins,
    RegisterPluginManifest {
        manifest: PluginManifest,
    },
    #[serde(rename_all = "camelCase")]
    ApprovePluginStart {
        plugin_id: String,
    },
    #[serde(rename_all = "camelCase")]
    EnablePluginTools {
        plugin_id: String,
    },
    #[serde(rename_all = "camelCase")]
    DisablePlugin {
        plugin_id: String,
    },
    #[serde(rename_all = "camelCase")]
    DeletePlugin {
        plugin_id: String,
    },
    #[serde(rename_all = "camelCase")]
    SetPluginToolAutoApprove {
        plugin_id: String,
        tool_name: String,
        auto_approve: bool,
    },
    ListGuardRules,
    SaveUserGuardRule {
        rule: UserGuardRule,
    },
    #[serde(rename_all = "camelCase")]
    DeleteUserGuardRule {
        rule_id: String,
    },
    SaveRuleException {
        exception: GuardRuleException,
    },
    #[serde(rename_all = "camelCase")]
    DeleteRuleException {
        exception_id: String,
    },
    ResetGuardRules,
    ListAgentRoles,
    SaveCustomRole {
        role: CustomRoleConfig,
    },
    #[serde(rename_all = "camelCase")]
    DeleteCustomRole {
        role_id: String,
    },
    RunDiagnose,
    ListStartupCleanupFailures,
    // Goal v0.3.0: Feedback, Monitor, Skills/Tags, Schedules, Todos/Tasks, Code Metrics, Versions
    #[serde(rename_all = "camelCase")]
    SubmitFeedback {
        title: String,
        description: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        error_code: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        source_file: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        source_line: Option<u32>,
        #[serde(default)]
        #[ts(optional = nullable)]
        module_path: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        run_id: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        conversation_id: Option<String>,
        #[serde(default)]
        tags: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    ListFeedback {
        #[serde(default)]
        #[ts(optional = nullable)]
        status: Option<FeedbackStatus>,
        #[serde(default)]
        #[ts(optional = nullable)]
        tag: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        limit: Option<u32>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateFeedbackStatus {
        feedback_id: String,
        status: FeedbackStatus,
    },
    #[serde(rename_all = "camelCase")]
    GetMonitorDashboard {
        #[serde(default)]
        #[ts(optional = nullable)]
        window_hours: Option<u32>,
    },
    GetCodeMetrics,
    ListVersionMilestones,
    SaveSkill {
        skill: Skill,
    },
    #[serde(rename_all = "camelCase")]
    DeleteSkill {
        skill_id: String,
    },
    ExportSkills,
    ImportSkills {
        skills: Vec<Skill>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateConversationTags {
        conversation_id: String,
        tags: Vec<String>,
    },
    ListScheduleJobs,
    SaveScheduleJob {
        job: ScheduleJob,
    },
    #[serde(rename_all = "camelCase")]
    ListScheduleVersions {
        job_id: String,
    },
    /// CREAO-16: makes `revision` current again as a new version; `expected_revision` is the
    /// newest version the caller saw.
    #[serde(rename_all = "camelCase")]
    RestoreScheduleVersion {
        job_id: String,
        revision: u32,
        expected_revision: u32,
    },
    #[serde(rename_all = "camelCase")]
    DeleteScheduleJob {
        job_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ToggleScheduleJob {
        job_id: String,
        enabled: bool,
    },
    #[serde(rename_all = "camelCase")]
    RunScheduleJobNow {
        job_id: String,
        /// One-time text appended to this run's message only (CREAO-10); the job is unchanged.
        #[serde(default)]
        #[ts(optional = nullable)]
        input: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ListScheduleRuns {
        #[serde(default)]
        #[ts(optional = nullable)]
        job_id: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        limit: Option<u32>,
    },
    #[serde(rename_all = "camelCase")]
    ListTodos {
        #[serde(default)]
        #[ts(optional = nullable)]
        include_done: Option<bool>,
        #[serde(default)]
        #[ts(optional = nullable)]
        tag: Option<String>,
    },
    SaveTodo {
        todo: TodoItem,
    },
    #[serde(rename_all = "camelCase")]
    DeleteTodo {
        todo_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListWorkTasks {
        #[serde(default)]
        #[ts(optional = nullable)]
        status: Option<WorkTaskStatus>,
        #[serde(default)]
        #[ts(optional = nullable)]
        assigned_role: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        tag: Option<String>,
    },
    SaveWorkTask {
        task: WorkTaskItem,
    },
    #[serde(rename_all = "camelCase")]
    DeleteWorkTask {
        task_id: String,
    },
    // Round 3 v0.4.0: Workspace/Git/Checkpoints, Permissions, Managed Terminal, CLI Probe, Workflow & Background Tasks
    #[serde(rename_all = "camelCase")]
    BindWorkspace {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        workspace_root: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CreateWorkspace {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        name: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    RevealWorkspace {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    GetWorkspaceStatus {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    CreateGitWorktree {
        conversation_id: String,
        branch_name: String,
    },
    #[serde(rename_all = "camelCase")]
    GetGitDiff {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    GetStructuredDiff {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        scope: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        checkpoint_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CreateCheckpoint {
        conversation_id: String,
        label: String,
    },
    #[serde(rename_all = "camelCase")]
    RollbackCheckpoint {
        conversation_id: String,
        checkpoint_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        truncate_conversation: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    RevertCheckpointFile {
        conversation_id: String,
        checkpoint_id: String,
        file_path: String,
    },
    #[serde(rename_all = "camelCase")]
    SetConversationPermission {
        conversation_id: String,
        mode: PermissionMode,
    },
    ExecuteTerminalCommand {
        req: TerminalExecRequest,
    },
    #[serde(rename_all = "camelCase")]
    CancelTerminalCommand {
        exec_id: String,
    },
    #[serde(rename_all = "camelCase")]
    GetWorkflowState {
        conversation_id: String,
    },
    SaveWorkflowPlan {
        state: WorkflowState,
    },
    #[serde(rename_all = "camelCase")]
    ApproveWorkflowPlan {
        conversation_id: String,
        /// CREAO-12: the revision (`updatedAt`) the user reviewed; a changed plan is refused.
        #[serde(default)]
        expected_updated_at: Option<String>,
    },
    /// CREAO-12: sends the approved plan's summary and unfinished steps to the conversation's
    /// agent as one tracked, cancellable run.
    #[serde(rename_all = "camelCase")]
    RunApprovedWorkflow {
        conversation_id: String,
        expected_updated_at: String,
    },
    #[serde(rename_all = "camelCase")]
    AdvanceWorkflowStage {
        conversation_id: String,
        stage: WorkflowStage,
    },
    ListBackgroundTasks,
    #[serde(rename_all = "camelCase")]
    CancelBackgroundTask {
        task_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListWorkspaceHooks {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ApproveWorkspaceHooks {
        conversation_id: String,
        config_sha256: String,
    },
    #[serde(rename_all = "camelCase")]
    GenerateCommitMessage {
        conversation_id: String,
        #[serde(default)]
        files: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    GenerateBranchName {
        #[serde(default)]
        #[ts(optional = nullable)]
        conversation_id: Option<String>,
        user_message: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        naming_mode: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CommitWorkspaceChanges {
        conversation_id: String,
        subject: String,
        #[serde(default)]
        body: String,
        files: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    PushWorkspaceBranch {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        remote: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        branch: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    StartPromptFanout {
        conversation_id: String,
        prompt: String,
        targets: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    GetFanoutSession {
        #[serde(default)]
        #[ts(optional = nullable)]
        session_id: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        conversation_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MergeFanoutBranch {
        session_id: String,
        branch_id: String,
    },
    #[serde(rename_all = "camelCase")]
    DiscardFanout {
        session_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ListQueuedMessages {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    EnqueueMessage {
        conversation_id: String,
        content: String,
        #[serde(default)]
        attachments: Vec<Attachment>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateQueuedMessage {
        message_id: String,
        content: String,
    },
    #[serde(rename_all = "camelCase")]
    DeleteQueuedMessage {
        message_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ResumeMessageQueue {
        conversation_id: String,
    },
    #[serde(rename_all = "camelCase")]
    InjectRunMessage {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        run_id: Option<String>,
        content: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        queued_message_id: Option<String>,
    },
    // Computer Use (vercel-labs/agent-desktop + Orca guardrails)
    GetComputerStatus,
    #[serde(rename_all = "camelCase")]
    ListComputerWindows {
        #[serde(default)]
        #[ts(optional = nullable)]
        app: Option<String>,
    },
    SnapshotComputer {
        req: ComputerSnapshotRequest,
    },
    CaptureComputerScreenshot {
        req: ComputerScreenshotRequest,
    },
    #[serde(rename_all = "camelCase")]
    ExecuteComputerAction {
        #[serde(default)]
        #[ts(optional = nullable)]
        conversation_id: Option<String>,
        req: ComputerActionRequest,
    },
    StopComputerControl,
    #[serde(rename_all = "camelCase")]
    BrowseLocalDirectories {
        #[serde(default)]
        #[ts(optional = nullable)]
        path: Option<String>,
    },
    PickNativeFolder,
    CheckNarrationEngine,
    RenderNarration {
        text: String,
    },
    CheckTranscriptionEngine,
    TranscribeAudio {
        wav: String,
    },
    CheckVideoEncoder,
    #[serde(rename_all = "camelCase")]
    BeginVideoExport {
        image_count: u32,
        total_millis: u32,
    },
    #[serde(rename_all = "camelCase")]
    AppendVideoFrame {
        export_id: String,
        millis: u32,
        /// The studio's 1280 × 720 canvas as a base64 PNG.
        png: String,
    },
    #[serde(rename_all = "camelCase")]
    FinishVideoExport {
        export_id: String,
    },
    #[serde(rename_all = "camelCase")]
    CancelVideoExport {
        export_id: String,
    },
    NoexpAccountStatus,
    NoexpAccountRefresh,
    #[serde(rename_all = "camelCase")]
    NoexpAccountSetup {
        device_name: String,
    },
    #[serde(rename_all = "camelCase")]
    NoexpSignOut {
        clear_app_key: bool,
    },
    #[serde(rename_all = "camelCase")]
    NoexpSignInStart {
        device_name: String,
        callback_copy: crate::account::CallbackCopy,
    },
    #[serde(rename_all = "camelCase")]
    NoexpSignInCancel {
        login_id: String,
    },
    #[serde(rename_all = "camelCase")]
    NoexpSignInOpen {
        login_id: String,
    },
    OpenNoexpPage {
        page: crate::account::GatewayPage,
    },
    #[serde(rename_all = "camelCase")]
    ListWorkspaceEntries {
        conversation_id: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        rel_dir: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        committed: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    ReadWorkspaceFile {
        conversation_id: String,
        rel_path: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        committed: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    WriteWorkspaceFile {
        conversation_id: String,
        rel_path: String,
        content: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        expected_revision: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MutateWorkspaceEntry {
        conversation_id: String,
        op: kernel::WorkspaceEntryOp,
        rel_path: String,
        #[serde(default)]
        #[ts(optional = nullable)]
        target_rel_path: Option<String>,
        #[serde(default)]
        #[ts(optional = nullable)]
        confirm_recursive: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    InitWorkspaceGit {
        conversation_id: String,
    },
}
