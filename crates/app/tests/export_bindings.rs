//! The one TypeScript binding export for every `#[derive(TS)]` type: kernel's shared contracts
//! plus the types owned by `core`, `store` and `app` (`pnpm gen:bindings` runs this test).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use app::account::{AccountPages, AccountStatus, GatewayPage};
use app::code_metrics::{CodeMetricsSnapshot, ReuseMetric};
use app::diagnose::DiagnoseReport;
use app::dispatch_narration::NarrationEngine;
use app::dispatch_plugins::{EnabledPluginTool, ListedPlugin};
use app::dispatch_transcription::TranscriptionEngine;
use app::dispatch_video_export::VideoEncoderInfo;
use app::local_folders::{BrowseLocalDirsResult, LocalDirEntry, WorkspaceBinding};
use app::startup_cleanup::StartupCleanupFailure;
use app::Command;
use core::guard::user_rules::{GuardRuleSummary, GuardRulesSnapshot};
use core::guard::workspace_files::WorkspaceFileContent;
use core::prompt::compiler::PromptEnhanceResult;
use core::prompt::text_gen::CommitMessageDraft;
use core::run::hooks::WorkspaceHookSummary;
use core::run::prepare::RunStartedResponse;
use core::run::role_resolution::AgentRoleInfo;
use core::tools::ssh_manager::{SshExecResult, SshRemoteFile, SshRemoteListing};
use kernel::{
    AppErrorPayload, AskDecision, AskKind, AskRequest, AskResolvedPayload, Attachment,
    BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, BrowserAction,
    BrowserControlState, BrowserExecRequest, BrowserExecResult, BrowserHandOffInfo,
    BrowserProfileInfo, BrowserSpaceState, BrowserSpaceStatus, CapabilityKind, ClientLogEntry,
    CompactionEndPayload, CompactionLevel, CompactionSegment, CompactionStartPayload,
    ComputerAction, ComputerActionRequest, ComputerActionResult, ComputerBounds,
    ComputerControlPayload, ComputerPermissionState, ComputerPermissions,
    ComputerScreenshotRequest, ComputerScreenshotResult, ComputerSnapshotRequest,
    ComputerSnapshotResult, ComputerStatus, ComputerTreeDiff, ComputerTreeDiffEntry,
    ComputerTreeDiffKind, ComputerWindowInfo, Conversation, ConversationCapability,
    ConversationPalaceMount, ConversationTitleUpdatedPayload, ConversationTreeView,
    ConversationWorkspaceCreatedPayload, CustomRoleConfig, DiffFile, DiffHunk, DiffLine,
    DirectDelegation, ErrorClass, FanoutBranchSummary, FanoutSessionView, FeedbackStatus,
    GitCheckpoint, GlobalConfig, GroupRoundStarted, GuardRuleException, HealthCheckItem,
    HealthCheckStatus, InterruptedRunInfo, MemoryBackendKind, MemoryEntry, MemoryRememberedPayload,
    MemorySearchHit, MemorySource, MessageNode, MessageQueueSnapshot, MessageRole, ModelSpec,
    PalaceConfig, PermissionMode, PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
    QueuedMessage, QueuedMessageStatus, ReasoningEffort, RetryMessageRequest, RiskCategory,
    RuleLayer, RunAttemptResetPayload, RunDeltaPayload, RunDonePayload, RunErrorPayload, RunEvent,
    RunPhase, RunPhasePayload, RunTraceEvent, RunUsagePayload, ScheduleJob, ScheduleTrigger,
    SendMessageRequest, SitePermission, Skill, SkillCategory, SshConfigAlias, SshExecRequest,
    SshHostConfig, SshHostState, SshHostSummary, SshPortForward, StoredOutput, StructuredDiff,
    TerminalExecRequest, TerminalExecResult, TerminalStreamChunkPayload, TodoItem, TodoPriority,
    TokenBudget, TokenUsage, UserGuardRule, UserRuleAction, WorkTaskItem, WorkTaskStatus,
    WorkflowPlanStep, WorkflowStage, WorkflowState, WorkspaceEntryOp, WorkspaceStatus,
    WorktreeMergeOutcome,
};
use kernel::{WorkspaceFileEntry, WorktreeCleanupStep};
use store::{
    ErrorHotspot, FeedbackReport, MetricBucket, MonitorDashboardSnapshot, ScheduleRunRecord,
    ScheduleVersionHistory, VersionMilestone,
};
use ts_rs::TS;

fn export_all_to_dir(dir: &Path) {
    std::fs::create_dir_all(dir).expect("create TS bindings export directory");

    MessageRole::export_all_to(dir).expect("export MessageRole");
    Attachment::export_all_to(dir).expect("export Attachment");
    TokenUsage::export_all_to(dir).expect("export TokenUsage");
    MessageNode::export_all_to(dir).expect("export MessageNode");
    GroupRoundStarted::export_all_to(dir).expect("export GroupRoundStarted");
    Conversation::export_all_to(dir).expect("export Conversation");
    ModelSpec::export_all_to(dir).expect("export ModelSpec");
    Skill::export_all_to(dir).expect("export Skill");
    GlobalConfig::export_all_to(dir).expect("export GlobalConfig");
    TokenBudget::export_all_to(dir).expect("export TokenBudget");
    CompactionLevel::export_all_to(dir).expect("export CompactionLevel");
    CompactionSegment::export_all_to(dir).expect("export CompactionSegment");
    InterruptedRunInfo::export_all_to(dir).expect("export InterruptedRunInfo");
    ConversationTreeView::export_all_to(dir).expect("export ConversationTreeView");
    RunPhase::export_all_to(dir).expect("export RunPhase");
    RiskCategory::export_all_to(dir).expect("export RiskCategory");
    AskKind::export_all_to(dir).expect("export AskKind");
    RuleLayer::export_all_to(dir).expect("export RuleLayer");
    AskDecision::export_all_to(dir).expect("export AskDecision");
    AskRequest::export_all_to(dir).expect("export AskRequest");
    BrowserAction::export_all_to(dir).expect("export BrowserAction");
    BrowserSpaceStatus::export_all_to(dir).expect("export BrowserSpaceStatus");
    BrowserSpaceState::export_all_to(dir).expect("export BrowserSpaceState");
    BrowserExecResult::export_all_to(dir).expect("export BrowserExecResult");
    BrowserExecRequest::export_all_to(dir).expect("export BrowserExecRequest");
    SendMessageRequest::export_all_to(dir).expect("export SendMessageRequest");
    RetryMessageRequest::export_all_to(dir).expect("export RetryMessageRequest");
    RunStartedResponse::export_all_to(dir).expect("export RunStartedResponse");
    PromptEnhanceResult::export_all_to(dir).expect("export PromptEnhanceResult");
    CapabilityKind::export_all_to(dir).expect("export CapabilityKind");
    ConversationCapability::export_all_to(dir).expect("export ConversationCapability");
    BrowserControlState::export_all_to(dir).expect("export BrowserControlState");
    BrowserProfileInfo::export_all_to(dir).expect("export BrowserProfileInfo");
    SitePermission::export_all_to(dir).expect("export SitePermission");
    BrowserHandOffInfo::export_all_to(dir).expect("export BrowserHandOffInfo");
    MemoryBackendKind::export_all_to(dir).expect("export MemoryBackendKind");
    PalaceConfig::export_all_to(dir).expect("export PalaceConfig");
    MemorySource::export_all_to(dir).expect("export MemorySource");
    MemoryEntry::export_all_to(dir).expect("export MemoryEntry");
    MemorySearchHit::export_all_to(dir).expect("export MemorySearchHit");
    ConversationPalaceMount::export_all_to(dir).expect("export ConversationPalaceMount");
    StoredOutput::export_all_to(dir).expect("export StoredOutput");
    SshHostState::export_all_to(dir).expect("export SshHostState");
    SshPortForward::export_all_to(dir).expect("export SshPortForward");
    SshHostConfig::export_all_to(dir).expect("export SshHostConfig");
    SshHostSummary::export_all_to(dir).expect("export SshHostSummary");
    SshConfigAlias::export_all_to(dir).expect("export SshConfigAlias");
    SshExecRequest::export_all_to(dir).expect("export SshExecRequest");
    SshExecResult::export_all_to(dir).expect("export SshExecResult");
    SshRemoteListing::export_all_to(dir).expect("export SshRemoteListing");
    SshRemoteFile::export_all_to(dir).expect("export SshRemoteFile");

    PluginStatus::export_all_to(dir).expect("export PluginStatus");
    PluginManifest::export_all_to(dir).expect("export PluginManifest");
    PluginToolInfo::export_all_to(dir).expect("export PluginToolInfo");
    PluginRecord::export_all_to(dir).expect("export PluginRecord");
    ListedPlugin::export_all_to(dir).expect("export ListedPlugin");
    EnabledPluginTool::export_all_to(dir).expect("export EnabledPluginTool");
    UserRuleAction::export_all_to(dir).expect("export UserRuleAction");
    GuardRuleSummary::export_all_to(dir).expect("export GuardRuleSummary");
    UserGuardRule::export_all_to(dir).expect("export UserGuardRule");
    GuardRuleException::export_all_to(dir).expect("export GuardRuleException");
    GuardRulesSnapshot::export_all_to(dir).expect("export GuardRulesSnapshot");
    CustomRoleConfig::export_all_to(dir).expect("export CustomRoleConfig");
    AgentRoleInfo::export_all_to(dir).expect("export AgentRoleInfo");
    HealthCheckStatus::export_all_to(dir).expect("export HealthCheckStatus");
    HealthCheckItem::export_all_to(dir).expect("export HealthCheckItem");
    DiagnoseReport::export_all_to(dir).expect("export DiagnoseReport");
    StartupCleanupFailure::export_all_to(dir).expect("export StartupCleanupFailure");

    SkillCategory::export_all_to(dir).expect("export SkillCategory");
    FeedbackStatus::export_all_to(dir).expect("export FeedbackStatus");
    FeedbackReport::export_all_to(dir).expect("export FeedbackReport");
    ErrorHotspot::export_all_to(dir).expect("export ErrorHotspot");
    MetricBucket::export_all_to(dir).expect("export MetricBucket");
    MonitorDashboardSnapshot::export_all_to(dir).expect("export MonitorDashboardSnapshot");
    VersionMilestone::export_all_to(dir).expect("export VersionMilestone");
    ScheduleTrigger::export_all_to(dir).expect("export ScheduleTrigger");
    ScheduleJob::export_all_to(dir).expect("export ScheduleJob");
    ScheduleRunRecord::export_all_to(dir).expect("export ScheduleRunRecord");
    ScheduleVersionHistory::export_all_to(dir).expect("export ScheduleVersionHistory");
    TodoPriority::export_all_to(dir).expect("export TodoPriority");
    TodoItem::export_all_to(dir).expect("export TodoItem");
    WorkTaskStatus::export_all_to(dir).expect("export WorkTaskStatus");
    WorkTaskItem::export_all_to(dir).expect("export WorkTaskItem");
    ReuseMetric::export_all_to(dir).expect("export ReuseMetric");
    CodeMetricsSnapshot::export_all_to(dir).expect("export CodeMetricsSnapshot");

    PermissionMode::export_all_to(dir).expect("export PermissionMode");
    DirectDelegation::export_all_to(dir).expect("export DirectDelegation");
    ReasoningEffort::export_all_to(dir).expect("export ReasoningEffort");
    GitCheckpoint::export_all_to(dir).expect("export GitCheckpoint");
    DiffLine::export_all_to(dir).expect("export DiffLine");
    DiffHunk::export_all_to(dir).expect("export DiffHunk");
    DiffFile::export_all_to(dir).expect("export DiffFile");
    StructuredDiff::export_all_to(dir).expect("export StructuredDiff");
    CommitMessageDraft::export_all_to(dir).expect("export CommitMessageDraft");
    WorkspaceStatus::export_all_to(dir).expect("export WorkspaceStatus");
    BrowseLocalDirsResult::export_all_to(dir).expect("export BrowseLocalDirsResult");
    NarrationEngine::export_all_to(dir).expect("export NarrationEngine");
    TranscriptionEngine::export_all_to(dir).expect("export TranscriptionEngine");
    VideoEncoderInfo::export_all_to(dir).expect("export VideoEncoderInfo");
    LocalDirEntry::export_all_to(dir).expect("export LocalDirEntry");
    WorkspaceBinding::export_all_to(dir).expect("export WorkspaceBinding");
    WorkspaceEntryOp::export_all_to(dir).expect("export WorkspaceEntryOp");
    WorkspaceFileContent::export_all_to(dir).expect("export WorkspaceFileContent");
    WorkspaceFileEntry::export_all_to(dir).expect("export WorkspaceFileEntry");
    WorktreeCleanupStep::export_all_to(dir).expect("export WorktreeCleanupStep");
    TerminalExecRequest::export_all_to(dir).expect("export TerminalExecRequest");
    TerminalExecResult::export_all_to(dir).expect("export TerminalExecResult");
    WorkflowStage::export_all_to(dir).expect("export WorkflowStage");
    WorkflowPlanStep::export_all_to(dir).expect("export WorkflowPlanStep");
    WorkflowState::export_all_to(dir).expect("export WorkflowState");
    BackgroundTaskKind::export_all_to(dir).expect("export BackgroundTaskKind");
    BackgroundTaskStatus::export_all_to(dir).expect("export BackgroundTaskStatus");
    BackgroundTaskInfo::export_all_to(dir).expect("export BackgroundTaskInfo");
    WorkspaceHookSummary::export_all_to(dir).expect("export WorkspaceHookSummary");
    WorktreeMergeOutcome::export_all_to(dir).expect("export WorktreeMergeOutcome");
    FanoutBranchSummary::export_all_to(dir).expect("export FanoutBranchSummary");
    FanoutSessionView::export_all_to(dir).expect("export FanoutSessionView");
    QueuedMessageStatus::export_all_to(dir).expect("export QueuedMessageStatus");
    QueuedMessage::export_all_to(dir).expect("export QueuedMessage");
    MessageQueueSnapshot::export_all_to(dir).expect("export MessageQueueSnapshot");
    TerminalStreamChunkPayload::export_all_to(dir).expect("export TerminalStreamChunkPayload");
    ConversationWorkspaceCreatedPayload::export_all_to(dir)
        .expect("export ConversationWorkspaceCreatedPayload");
    ComputerControlPayload::export_all_to(dir).expect("export ComputerControlPayload");
    CompactionStartPayload::export_all_to(dir).expect("export CompactionStartPayload");
    CompactionEndPayload::export_all_to(dir).expect("export CompactionEndPayload");
    ConversationTitleUpdatedPayload::export_all_to(dir)
        .expect("export ConversationTitleUpdatedPayload");

    RunPhasePayload::export_all_to(dir).expect("export RunPhasePayload");
    RunDeltaPayload::export_all_to(dir).expect("export RunDeltaPayload");
    RunAttemptResetPayload::export_all_to(dir).expect("export RunAttemptResetPayload");
    RunDonePayload::export_all_to(dir).expect("export RunDonePayload");
    RunErrorPayload::export_all_to(dir).expect("export RunErrorPayload");
    RunUsagePayload::export_all_to(dir).expect("export RunUsagePayload");
    AskResolvedPayload::export_all_to(dir).expect("export AskResolvedPayload");
    ComputerPermissionState::export_all_to(dir).expect("export ComputerPermissionState");
    ComputerPermissions::export_all_to(dir).expect("export ComputerPermissions");
    ComputerStatus::export_all_to(dir).expect("export ComputerStatus");
    ComputerBounds::export_all_to(dir).expect("export ComputerBounds");
    ComputerWindowInfo::export_all_to(dir).expect("export ComputerWindowInfo");
    ComputerTreeDiffKind::export_all_to(dir).expect("export ComputerTreeDiffKind");
    ComputerTreeDiffEntry::export_all_to(dir).expect("export ComputerTreeDiffEntry");
    ComputerTreeDiff::export_all_to(dir).expect("export ComputerTreeDiff");
    ComputerSnapshotRequest::export_all_to(dir).expect("export ComputerSnapshotRequest");
    ComputerSnapshotResult::export_all_to(dir).expect("export ComputerSnapshotResult");
    ComputerAction::export_all_to(dir).expect("export ComputerAction");
    ComputerActionRequest::export_all_to(dir).expect("export ComputerActionRequest");
    ComputerActionResult::export_all_to(dir).expect("export ComputerActionResult");
    ComputerScreenshotRequest::export_all_to(dir).expect("export ComputerScreenshotRequest");
    ComputerScreenshotResult::export_all_to(dir).expect("export ComputerScreenshotResult");

    MemoryRememberedPayload::export_all_to(dir).expect("export MemoryRememberedPayload");
    RunEvent::export_all_to(dir).expect("export RunEvent");
    Command::export_all_to(dir).expect("export Command");
    kernel::AccountSummary::export_all_to(dir).expect("export AccountSummary");
    app::account::SignOutResult::export_all_to(dir).expect("export SignOutResult");
    app::account::SignInStarted::export_all_to(dir).expect("export SignInStarted");
    AccountStatus::export_all_to(dir).expect("export AccountStatus");
    AccountPages::export_all_to(dir).expect("export AccountPages");
    GatewayPage::export_all_to(dir).expect("export GatewayPage");
    ErrorClass::export_all_to(dir).expect("export ErrorClass");
    AppErrorPayload::export_all_to(dir).expect("export AppErrorPayload");
    RunTraceEvent::export_all_to(dir).expect("export RunTraceEvent");
    ClientLogEntry::export_all_to(dir).expect("export ClientLogEntry");
}

fn read_ts_files(dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("read bindings dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name().to_string_lossy().to_string();
        // `CommandResultMap.ts` is written and checked by the command registry's own test.
        if name.ends_with(".ts") && name != "index.ts" && name != "CommandResultMap.ts" {
            let content = std::fs::read_to_string(entry.path()).expect("read ts file");
            map.insert(name, content);
        }
    }
    map
}

#[test]
fn export_all_ts_bindings() {
    if let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") {
        export_all_to_dir(Path::new(&dir));
        return;
    }

    let committed_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("src")
        .join("core")
        .join("bindings");
    assert!(
        committed_dir.is_dir(),
        "src/core/bindings/ is missing; run `pnpm gen:bindings`"
    );

    let temp_dir = std::env::temp_dir().join(format!("noexp-ts-rs-check-{}", std::process::id()));
    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir).expect("clean temp dir");
    }
    export_all_to_dir(&temp_dir);

    let expected = read_ts_files(&temp_dir);
    let actual = read_ts_files(&committed_dir);
    let _ = std::fs::remove_dir_all(&temp_dir);

    for (file, content) in &expected {
        assert!(
            !content.contains("bigint"),
            "Generated binding {file} contains `bigint`; annotate u64/usize fields with #[ts(type = \"number\")]"
        );
    }

    assert_eq!(
        actual, expected,
        "Committed src/core/bindings/*.ts is out of sync with the Rust types; run `pnpm gen:bindings`"
    );
}
