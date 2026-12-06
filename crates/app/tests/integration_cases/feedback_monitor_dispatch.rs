//! 职责：`crates/app` 集成测试用例模块 `feedback_monitor_dispatch`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Goal Phase 1A end-to-end dispatch smoke tests for split dispatchers:
//! `dispatch_monitor`, `dispatch_schedule`, and `dispatch_tasks`.

use std::sync::Arc;

use app::AppContext;
use app::Command;
use kernel::{
    Conversation, FeedbackStatus, RunEvent, ScheduleJob, ScheduleTrigger, Skill, SkillCategory,
    TodoItem, TodoPriority, WorkTaskItem, WorkTaskStatus,
};
use store::{FeedbackReport, MonitorDashboardSnapshot, ScheduleRunRecord, VersionMilestone};

#[test]
fn goal_phase1a_split_dispatchers_cover_feedback_monitor_skills_schedules_todos_tasks_and_versions()
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("in-memory AppContext");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});

        // 1. Conversation tags
        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Phase 1A".to_string()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("create conversation"),
        )
        .expect("parse conversation");

        let tagged: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::UpdateConversationTags {
                    conversation_id: conv.id.clone(),
                    tags: vec!["Research".to_string(), "P0".to_string()],
                },
                Arc::clone(&sink),
            )
            .await
            .expect("update tags"),
        )
        .expect("parse tagged conv");
        assert_eq!(tagged.tags, vec!["research".to_string(), "p0".to_string()]);

        // 2. Skill preset CRUD + export/import
        let saved_skill: Skill = serde_json::from_value(
            ctx.dispatch(
                Command::SaveSkill {
                    skill: Skill {
                        id: "custom-research-skill".to_string(),
                        title: "Literature Audit".to_string(),
                        subtitle: "Systematic citation verification".to_string(),
                        icon: "book".to_string(),
                        system_prompt: "Verify every paper citation.".to_string(),
                        enabled_tools: vec!["fetch_ref".to_string()],
                        default_model: "gpt-4.1".to_string(),
                        category: SkillCategory::Research,
                        tags: vec!["academic".to_string()],
                        version: "1.0.0".to_string(),
                        recommended_role: Some("research_scientist".to_string()),
                        allowed_tools: vec!["fetch_ref".to_string()],
                        checklist: vec!["Verify DOI".to_string()],
                        usage_count: 0,
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save skill"),
        )
        .expect("parse skill");
        assert_eq!(saved_skill.category, SkillCategory::Research);
        assert_eq!(saved_skill.tags, vec!["academic".to_string()]);

        let exported: Vec<Skill> = serde_json::from_value(
            ctx.dispatch(Command::ExportSkills, Arc::clone(&sink))
                .await
                .expect("export skills"),
        )
        .expect("parse exported");
        assert!(exported.iter().any(|s| s.id == "custom-research-skill"));

        // 3. Feedback + Monitor Dashboard
        let fb: FeedbackReport = serde_json::from_value(
            ctx.dispatch(
                Command::SubmitFeedback {
                    title: "SSE drop".to_string(),
                    description: "Reconnect failed".to_string(),
                    error_code: Some("NET-010".to_string()),
                    source_file: Some(r"crates\net\src\sse.rs".to_string()),
                    source_line: Some(142),
                    module_path: Some("net::sse".to_string()),
                    run_id: Some("run-99".to_string()),
                    conversation_id: Some(conv.id.clone()),
                    tags: vec!["web".to_string()],
                    contact_email: None,
                    upload_to_gateway: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("submit feedback"),
        )
        .expect("parse feedback");
        assert_eq!(fb.source_file.as_deref(), Some("crates/net/src/sse.rs"));
        assert_eq!(fb.status, FeedbackStatus::Open);

        let triaged: FeedbackReport = serde_json::from_value(
            ctx.dispatch(
                Command::UpdateFeedbackStatus {
                    feedback_id: fb.id.clone(),
                    status: FeedbackStatus::Triaged,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("triage feedback"),
        )
        .expect("parse triaged");
        assert_eq!(triaged.status, FeedbackStatus::Triaged);

        let dash: MonitorDashboardSnapshot = serde_json::from_value(
            ctx.dispatch(
                Command::GetMonitorDashboard {
                    window_hours: Some(24),
                },
                Arc::clone(&sink),
            )
            .await
            .expect("get monitor dashboard"),
        )
        .expect("parse dashboard");
        assert_eq!(dash.open_feedback, 1);

        // 4. Schedules + immediate run
        let job: ScheduleJob = serde_json::from_value(
            ctx.dispatch(
                Command::SaveScheduleJob {
                    job: ScheduleJob {
                        id: String::new(),
                        name: "Hourly Check".to_string(),
                        prompt: "Check repo health".to_string(),
                        skill_id: Some("custom-research-skill".to_string()),
                        role_id: Some("operations_specialist".to_string()),
                        conversation_id: Some(conv.id.clone()),
                        model: None,
                        timeout_secs: None,
                        trigger: ScheduleTrigger::Cron {
                            expr: "0 * * * *".to_string(),
                        },
                        enabled: true,
                        tags: vec!["ops".to_string()],
                        next_run_at: None,
                        last_run_at: None,
                        last_status: None,
                        run_count: 0,
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save schedule"),
        )
        .expect("parse job");

        let srun: ScheduleRunRecord = serde_json::from_value(
            ctx.dispatch(
                Command::RunScheduleJobNow {
                    job_id: job.id.clone(),
                    input: None,
                },
                Arc::clone(&sink),
            )
            .await
            .expect("run schedule now"),
        )
        .expect("parse schedule run");
        assert_eq!(srun.job_id, job.id);

        // 5. Todos + Work Tasks + Version Milestones
        let todo: TodoItem = serde_json::from_value(
            ctx.dispatch(
                Command::SaveTodo {
                    todo: TodoItem {
                        id: String::new(),
                        title: "Review Phase 1A".to_string(),
                        done: false,
                        priority: TodoPriority::High,
                        tags: vec!["phase1".to_string()],
                        due_at: None,
                        linked_task_id: None,
                        created_at: String::new(),
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save todo"),
        )
        .expect("parse todo");
        assert_eq!(todo.priority, TodoPriority::High);

        let task: WorkTaskItem = serde_json::from_value(
            ctx.dispatch(
                Command::SaveWorkTask {
                    task: WorkTaskItem {
                        id: String::new(),
                        parent_id: None,
                        title: "Cross-platform hardening".to_string(),
                        description: "Fix Win/Linux/macOS gaps".to_string(),
                        status: WorkTaskStatus::InProgress,
                        assigned_role: Some("software_engineer".to_string()),
                        tags: vec!["xplat".to_string()],
                        acceptance_criteria: vec!["CI green on 3 OSes".to_string()],
                        evidence_refs: Vec::new(),
                        linked_run_id: None,
                        progress_pct: 25,
                        created_at: String::new(),
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save work task"),
        )
        .expect("parse task");
        assert_eq!(task.progress_pct, 25);

        let milestones: Vec<VersionMilestone> = serde_json::from_value(
            ctx.dispatch(Command::ListVersionMilestones, Arc::clone(&sink))
                .await
                .expect("list version milestones"),
        )
        .expect("parse milestones");
        assert!(
            milestones.is_empty(),
            "fresh DB must not seed hardcoded version milestones"
        );
    });
}
