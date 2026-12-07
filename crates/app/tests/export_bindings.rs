//! 职责：统一导出 `kernel`、`core`、`store` 与 `app` 的全部 `#[derive(TS)]` TypeScript 契约类型。
//! 边界与依赖：归属 `crates/app` 集成测试，供 `pnpm gen:bindings` 与契约一致性门禁运行。
//! 核心不变量/约束：严禁出现 `bigint`；同时兼容合并前 `src/core/bindings/*.ts` 与合并后单一 `src/core/bindings.ts` 校验。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use app::account::{AccountPages, AccountStatus, GatewayPage};
use app::diagnose::DiagnoseReport;
use app::dispatch_plugins::{EnabledPluginTool, ListedPlugin};
use app::dispatch_studio::{NarrationEngine, TranscriptionEngine, VideoEncoderInfo};
use app::local_folders::{BrowseLocalDirsResult, LocalDirEntry, WorkspaceBinding};
use app::startup_cleanup::StartupCleanupFailure;
use app::Command;
use core::guard::hooks::WorkspaceHookSummary;
use core::guard::user_rules::{GuardRuleSummary, GuardRulesSnapshot};
use core::guard::workspace_files::WorkspaceFileContent;
use core::orchestrate::roles::AgentRoleInfo;
use core::prompt::text_gen::{CommitMessageDraft, PromptEnhanceResult};
use core::tools::ssh_manager::{SshExecResult, SshRemoteFile, SshRemoteListing};
use kernel::RunStartedResponse;
use kernel::{
    AppErrorPayload, AskDecision, AskKind, AskRequest, AskResolvedPayload, Attachment,
    BackgroundTaskInfo, BackgroundTaskKind, BackgroundTaskStatus, BrowserAction,
    BrowserControlState, BrowserExecRequest, BrowserExecResult, BrowserHandOffInfo,
    BrowserProfileInfo, BrowserSpaceState, BrowserSpaceStatus, CapabilityKind, ClearRunQueueResult,
    ClientLogEntry, CompactionEndPayload, CompactionLevel, CompactionSegment,
    CompactionStartPayload, ComputerAction, ComputerActionRequest, ComputerActionResult,
    ComputerBounds, ComputerControlPayload, ComputerPermissionState, ComputerPermissions,
    ComputerScreenshotRequest, ComputerScreenshotResult, ComputerSnapshotRequest,
    ComputerSnapshotResult, ComputerStatus, ComputerTreeDiff, ComputerTreeDiffEntry,
    ComputerTreeDiffKind, ComputerWindowInfo, Conversation, ConversationCapability,
    ConversationPalaceMount, ConversationTitleUpdatedPayload, ConversationTreeView,
    ConversationWorkspaceCreatedPayload, CustomRoleConfig, DiffFile, DiffHunk, DiffLine,
    DirectDelegation, ErrorClass, FanoutBranchSummary, FanoutSessionView, FeedbackStatus,
    GitCheckpoint, GlobalConfig, GroupRoundStarted, GuardRuleException, HealthCheckItem,
    HealthCheckStatus, InterruptedRunInfo, MemoryBackendKind, MemoryEntry, MemoryRememberedPayload,
    MemorySearchHit, MemorySource, MessageNode, MessageQueueSnapshot, MessageRole,
    ModelProviderConfig, ModelSpec, PalaceConfig, PermissionMode, PersistedToolCall,
    PiDiscoveredSkill, PiExportHtmlResult, PiQueueDeliveryMode, PiUserBashResult, PluginManifest,
    PluginRecord, PluginStatus, PluginToolInfo, ProviderApiKind, QueuedMessage,
    QueuedMessageStatus, ReasoningEffort, RetryMessageRequest, RiskCategory, RuleLayer,
    RunAttemptResetPayload, RunDeltaPayload, RunDonePayload, RunErrorPayload, RunEvent, RunPhase,
    RunPhasePayload, RunToolExecutionPayload, RunTraceEvent, RunUsagePayload, ScheduleJob,
    ScheduleTrigger, SendMessageRequest, SitePermission, Skill, SkillCategory, SshConfigAlias,
    SshExecRequest, SshHostConfig, SshHostState, SshHostSummary, SshPortForward, StoredOutput,
    StructuredDiff, SystemSkillContent, SystemSkillKind, SystemSkillPackStatus, SystemSkillPrefOp,
    SystemSkillPreferences, SystemSkillSummary, SystemSkillsCatalog, TerminalExecRequest,
    TerminalExecResult, TerminalStreamChunkPayload, TodoItem, TodoPriority, TokenBudget,
    TokenUsage, ToolExecutionPhase, UserGuardRule, UserRuleAction, WorkTaskItem, WorkTaskStatus,
    WorkflowPlanStep, WorkflowStage, WorkflowState, WorkspaceEntryOp, WorkspaceFileEntry,
    WorkspaceStatus, WorktreeCleanupStep, WorktreeMergeOutcome,
};
use store::{
    ErrorHotspot, FeedbackReport, MetricBucket, MonitorDashboardSnapshot, ScheduleRunRecord,
    ScheduleVersionHistory, VersionMilestone,
};
use ts_rs::TS;

macro_rules! export_types {
    ($dir:expr; $($ty:ty),+ $(,)?) => {
        $( <$ty>::export_all_to($dir).expect(concat!("export ", stringify!($ty))); )+
    };
}

fn export_all_to_dir(dir: &Path) {
    std::fs::create_dir_all(dir).expect("create TS bindings export directory");
    export_types!(dir;
        MessageRole, Attachment, TokenUsage, MessageNode, GroupRoundStarted, Conversation,
        ModelProviderConfig, ProviderApiKind, ModelSpec, Skill, GlobalConfig, TokenBudget, CompactionLevel, CompactionSegment,
        InterruptedRunInfo, ConversationTreeView, RunPhase, RiskCategory, AskKind, RuleLayer,
        AskDecision, AskRequest, BrowserAction, BrowserSpaceStatus, BrowserSpaceState,
        BrowserExecResult, BrowserExecRequest, SendMessageRequest, RetryMessageRequest,
        RunStartedResponse, PromptEnhanceResult, CapabilityKind, ConversationCapability,
        BrowserControlState, BrowserProfileInfo, SitePermission, BrowserHandOffInfo,
        MemoryBackendKind, PalaceConfig, MemorySource, MemoryEntry, MemorySearchHit,
        ConversationPalaceMount, StoredOutput, SshHostState, SshPortForward, SshHostConfig,
        SshHostSummary, SshConfigAlias, SshExecRequest, SshExecResult, SshRemoteListing,
        SshRemoteFile, PluginStatus, PluginManifest, PluginToolInfo, PluginRecord, ListedPlugin,
        EnabledPluginTool, UserRuleAction, GuardRuleSummary, UserGuardRule, GuardRuleException,
        GuardRulesSnapshot, CustomRoleConfig, AgentRoleInfo, HealthCheckStatus, HealthCheckItem,
        DiagnoseReport, StartupCleanupFailure, SkillCategory, FeedbackStatus, FeedbackReport,
        ErrorHotspot, MetricBucket, MonitorDashboardSnapshot, VersionMilestone, ScheduleTrigger,
        ScheduleJob, ScheduleRunRecord, ScheduleVersionHistory, TodoPriority, TodoItem,
        WorkTaskStatus, WorkTaskItem, PermissionMode, DirectDelegation, ReasoningEffort,
        GitCheckpoint, DiffLine, DiffHunk, DiffFile, StructuredDiff, CommitMessageDraft,
        WorkspaceStatus, BrowseLocalDirsResult, NarrationEngine, TranscriptionEngine,
        VideoEncoderInfo, LocalDirEntry, WorkspaceBinding, WorkspaceEntryOp, WorkspaceFileContent,
        WorkspaceFileEntry, WorktreeCleanupStep, TerminalExecRequest, TerminalExecResult,
        WorkflowStage, WorkflowPlanStep, WorkflowState, BackgroundTaskKind, BackgroundTaskStatus,
        BackgroundTaskInfo, WorkspaceHookSummary, WorktreeMergeOutcome, FanoutBranchSummary,
        FanoutSessionView, QueuedMessageStatus, QueuedMessage, MessageQueueSnapshot,
        TerminalStreamChunkPayload, ConversationWorkspaceCreatedPayload, ComputerControlPayload,
        CompactionStartPayload, CompactionEndPayload, ConversationTitleUpdatedPayload,
        RunPhasePayload, RunDeltaPayload, RunAttemptResetPayload, RunDonePayload, RunErrorPayload,
        RunUsagePayload, AskResolvedPayload, RunToolExecutionPayload, ToolExecutionPhase,
        PiQueueDeliveryMode, ClearRunQueueResult, PersistedToolCall, PiUserBashResult,
        PiExportHtmlResult, PiDiscoveredSkill, ComputerPermissionState, ComputerPermissions,
        ComputerStatus, ComputerBounds, ComputerWindowInfo, ComputerTreeDiffKind,
        ComputerTreeDiffEntry, ComputerTreeDiff, ComputerSnapshotRequest, ComputerSnapshotResult,
        ComputerAction, ComputerActionRequest, ComputerActionResult, ComputerScreenshotRequest,
        ComputerScreenshotResult, MemoryRememberedPayload, RunEvent, Command,
        kernel::AccountSummary, app::account::SignOutResult, app::account::SignInStarted,
        AccountStatus, AccountPages, GatewayPage, ErrorClass, AppErrorPayload, RunTraceEvent,
        ClientLogEntry, SystemSkillKind, SystemSkillPackStatus, SystemSkillSummary,
        SystemSkillPreferences, SystemSkillsCatalog, SystemSkillContent, SystemSkillPrefOp,
    );
}

fn read_ts_files(dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for entry in std::fs::read_dir(dir).expect("read bindings dir") {
        let entry = entry.expect("dir entry");
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".ts") && name != "index.ts" && name != "CommandResultMap.ts" {
            let content = std::fs::read_to_string(entry.path()).expect("read ts file");
            map.insert(name, content);
        }
    }
    map
}

fn strip_doc_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("/**") {
        out.push_str(&rest[..start]);
        match rest[start + 3..].find("*/") {
            Some(end) => rest = &rest[start + 3 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn clean_declaration(raw: &str) -> String {
    strip_doc_comments(raw)
        .lines()
        .map(str::trim_end)
        .filter(|line| {
            let t = line.trim();
            !t.is_empty()
                && !t.starts_with("// This file was generated")
                && !t.starts_with("import type ")
                && !t.starts_with("import {")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn export_all_ts_bindings() {
    if let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") {
        export_all_to_dir(Path::new(&dir));
        return;
    }

    let temp_dir = std::env::temp_dir().join(format!("noexp-ts-rs-check-{}", std::process::id()));
    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir).expect("clean temp dir");
    }
    export_all_to_dir(&temp_dir);
    let expected = read_ts_files(&temp_dir);
    std::fs::remove_dir_all(&temp_dir).expect("remove temp dir");

    for (file, content) in &expected {
        assert!(
            !content.contains("bigint"),
            "Generated binding {file} contains `bigint`; annotate u64/usize fields with #[ts(type = \"number\")]"
        );
    }

    let core_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/core");
    let single_file = core_dir.join("bindings.ts");
    if single_file.is_file() {
        let committed = std::fs::read_to_string(&single_file).expect("read src/core/bindings.ts");
        assert!(
            !committed.contains("bigint"),
            "src/core/bindings.ts contains `bigint`"
        );
        assert!(
            !committed.contains("CodeMetricsSnapshot"),
            "src/core/bindings.ts still contains retired CodeMetricsSnapshot; run `pnpm gen:bindings`"
        );
        for (file, content) in &expected {
            let decl = clean_declaration(content);
            if !decl.is_empty() {
                assert!(
                    committed.contains(&decl),
                    "src/core/bindings.ts is out of sync for {file}; run `pnpm gen:bindings`"
                );
            }
        }
        return;
    }

    let committed_dir = core_dir.join("bindings");
    assert!(
        committed_dir.is_dir(),
        "src/core/bindings.ts and src/core/bindings/ are both missing; run `pnpm gen:bindings`"
    );
    let mut actual = read_ts_files(&committed_dir);
    actual.remove("CodeMetricsSnapshot.ts");
    actual.remove("ReuseMetric.ts");
    if let Some(cmd_ts) = actual.get_mut("Command.ts") {
        *cmd_ts = cmd_ts.replace(" | { \"cmd\": \"get_code_metrics\" }", "");
    }
    let norm = |s: &str| {
        clean_declaration(s)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>(),
        "Exported binding file set changed"
    );
    for (file, exp) in &expected {
        assert_eq!(norm(&actual[file]), norm(exp), "Binding mismatch in {file}");
    }
}
