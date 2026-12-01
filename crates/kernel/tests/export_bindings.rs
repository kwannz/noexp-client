use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kernel::{
    AgentRoleInfo, AppErrorPayload, ApprovalDecision, ApprovalRequest, AskKind, Attachment,
    BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, BrowserAction,
    BrowserControlState, BrowserExecRequest, BrowserExecResult, BrowserHandOffInfo,
    BrowserProfileInfo, BrowserSpaceState, BrowserSpaceStatus, CapabilityKind, ClientLogEntry,
    CodeMetricsSnapshot, Command, CompactionLevel, CompactionSegment, ComputerAction,
    ComputerActionRequest, ComputerActionResult, ComputerBounds, ComputerPermissionState,
    ComputerPermissions, ComputerScreenshotRequest, ComputerScreenshotResult,
    ComputerSnapshotRequest, ComputerSnapshotResult, ComputerStatus, ComputerTreeDiff,
    ComputerTreeDiffEntry, ComputerTreeDiffKind, ComputerWindowInfo, Conversation,
    ConversationCapability, ConversationPalaceMount, ConversationTreeView, CustomRoleConfig,
    DiagnoseReport, ErrorClass, ErrorHotspot, ExternalCliTool, FeedbackReport, FeedbackStatus,
    GitCheckpoint, GlobalConfig, GuardRuleException, GuardRuleSummary, GuardRulesSnapshot,
    HarnessAttemptResetPayload, HarnessDeltaPayload, HarnessDonePayload, HarnessErrorPayload,
    HarnessEvent, HarnessPhase, HarnessPhasePayload, HealthCheckItem, HealthCheckStatus,
    HitlApprovalResolvedPayload, InterruptedRunInfo, MemoryBackendKind, MemoryEntry, MemoryRememberedPayload,
    MemorySearchHit, MemorySource, MessageNode, MessageRole, MetricBucket, ModelCalibration,
    ModelSpec, MonitorDashboardSnapshot, OffloadedRef, PalaceConfig, PermissionMode,
    PluginManifest, PluginRecord, PluginStatus, PluginToolInfo, PromptEnhanceResult,
    RetryMessageRequest, ReuseMetric, RiskCategory, RuleLayer, RunStartedResponse, RunTraceEvent,
    ScenarioPreset, ScheduleJob, ScheduleRunRecord, ScheduleTrigger, SendMessageRequest,
    SitePermission, SkillCategory, SshConfigAlias, SshExecRequest, SshExecResult, SshHostConfig,
    SshHostState, SshHostSummary, TelemetryConfig, TelemetryMode, TelemetryPreview,
    TerminalExecRequest, TerminalExecResult, TerminalStreamChunkPayload, TodoItem, TodoPriority,
    TokenBudget, TokenUsage, UserGuardRule, UserRuleAction, VersionMilestone, WorkTaskItem,
    WorkTaskStatus, WorkflowPlanStep, WorkflowStage, WorkflowState, WorkspaceStatus,
};
use ts_rs::TS;

fn export_all_to_dir(dir: &Path) {
    std::fs::create_dir_all(dir).expect("create TS bindings export directory");

    MessageRole::export_all_to(dir).expect("export MessageRole");
    Attachment::export_all_to(dir).expect("export Attachment");
    TokenUsage::export_all_to(dir).expect("export TokenUsage");
    MessageNode::export_all_to(dir).expect("export MessageNode");
    Conversation::export_all_to(dir).expect("export Conversation");
    ModelSpec::export_all_to(dir).expect("export ModelSpec");
    ScenarioPreset::export_all_to(dir).expect("export ScenarioPreset");
    GlobalConfig::export_all_to(dir).expect("export GlobalConfig");
    TokenBudget::export_all_to(dir).expect("export TokenBudget");
    CompactionLevel::export_all_to(dir).expect("export CompactionLevel");
    CompactionSegment::export_all_to(dir).expect("export CompactionSegment");
    ModelCalibration::export_all_to(dir).expect("export ModelCalibration");
    InterruptedRunInfo::export_all_to(dir).expect("export InterruptedRunInfo");
    ConversationTreeView::export_all_to(dir).expect("export ConversationTreeView");
    HarnessPhase::export_all_to(dir).expect("export HarnessPhase");
    RiskCategory::export_all_to(dir).expect("export RiskCategory");
    AskKind::export_all_to(dir).expect("export AskKind");
    RuleLayer::export_all_to(dir).expect("export RuleLayer");
    ApprovalDecision::export_all_to(dir).expect("export ApprovalDecision");
    ApprovalRequest::export_all_to(dir).expect("export ApprovalRequest");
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
    OffloadedRef::export_all_to(dir).expect("export OffloadedRef");
    SshHostState::export_all_to(dir).expect("export SshHostState");
    SshHostConfig::export_all_to(dir).expect("export SshHostConfig");
    SshHostSummary::export_all_to(dir).expect("export SshHostSummary");
    SshConfigAlias::export_all_to(dir).expect("export SshConfigAlias");
    SshExecRequest::export_all_to(dir).expect("export SshExecRequest");
    SshExecResult::export_all_to(dir).expect("export SshExecResult");

    PluginStatus::export_all_to(dir).expect("export PluginStatus");
    PluginManifest::export_all_to(dir).expect("export PluginManifest");
    PluginToolInfo::export_all_to(dir).expect("export PluginToolInfo");
    PluginRecord::export_all_to(dir).expect("export PluginRecord");
    UserRuleAction::export_all_to(dir).expect("export UserRuleAction");
    GuardRuleSummary::export_all_to(dir).expect("export GuardRuleSummary");
    UserGuardRule::export_all_to(dir).expect("export UserGuardRule");
    GuardRuleException::export_all_to(dir).expect("export GuardRuleException");
    GuardRulesSnapshot::export_all_to(dir).expect("export GuardRulesSnapshot");
    CustomRoleConfig::export_all_to(dir).expect("export CustomRoleConfig");
    AgentRoleInfo::export_all_to(dir).expect("export AgentRoleInfo");
    TelemetryMode::export_all_to(dir).expect("export TelemetryMode");
    TelemetryConfig::export_all_to(dir).expect("export TelemetryConfig");
    TelemetryPreview::export_all_to(dir).expect("export TelemetryPreview");
    HealthCheckStatus::export_all_to(dir).expect("export HealthCheckStatus");
    HealthCheckItem::export_all_to(dir).expect("export HealthCheckItem");
    DiagnoseReport::export_all_to(dir).expect("export DiagnoseReport");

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
    TodoPriority::export_all_to(dir).expect("export TodoPriority");
    TodoItem::export_all_to(dir).expect("export TodoItem");
    WorkTaskStatus::export_all_to(dir).expect("export WorkTaskStatus");
    WorkTaskItem::export_all_to(dir).expect("export WorkTaskItem");
    ReuseMetric::export_all_to(dir).expect("export ReuseMetric");
    CodeMetricsSnapshot::export_all_to(dir).expect("export CodeMetricsSnapshot");

    PermissionMode::export_all_to(dir).expect("export PermissionMode");
    GitCheckpoint::export_all_to(dir).expect("export GitCheckpoint");
    WorkspaceStatus::export_all_to(dir).expect("export WorkspaceStatus");
    ExternalCliTool::export_all_to(dir).expect("export ExternalCliTool");
    TerminalExecRequest::export_all_to(dir).expect("export TerminalExecRequest");
    TerminalExecResult::export_all_to(dir).expect("export TerminalExecResult");
    WorkflowStage::export_all_to(dir).expect("export WorkflowStage");
    WorkflowPlanStep::export_all_to(dir).expect("export WorkflowPlanStep");
    WorkflowState::export_all_to(dir).expect("export WorkflowState");
    BackgroundTaskKind::export_all_to(dir).expect("export BackgroundTaskKind");
    BackgroundTaskStatus::export_all_to(dir).expect("export BackgroundTaskStatus");
    BackgroundTaskInfo::export_all_to(dir).expect("export BackgroundTaskInfo");
    TerminalStreamChunkPayload::export_all_to(dir).expect("export TerminalStreamChunkPayload");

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

    HarnessPhasePayload::export_all_to(dir).expect("export HarnessPhasePayload");
    HarnessDeltaPayload::export_all_to(dir).expect("export HarnessDeltaPayload");
    HarnessAttemptResetPayload::export_all_to(dir).expect("export HarnessAttemptResetPayload");
    HarnessDonePayload::export_all_to(dir).expect("export HarnessDonePayload");
    HarnessErrorPayload::export_all_to(dir).expect("export HarnessErrorPayload");
    HitlApprovalResolvedPayload::export_all_to(dir).expect("export HitlApprovalResolvedPayload");
    MemoryRememberedPayload::export_all_to(dir).expect("export MemoryRememberedPayload");
    HarnessEvent::export_all_to(dir).expect("export HarnessEvent");
    Command::export_all_to(dir).expect("export Command");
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
        if name.ends_with(".ts") && name != "index.ts" {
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

    let temp_dir = std::env::temp_dir().join(format!(
        "noexp-ts-rs-check-{}",
        std::process::id()
    ));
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
        "Committed src/core/bindings/*.ts is out of sync with crates/kernel; run `pnpm gen:bindings`"
    );
}
