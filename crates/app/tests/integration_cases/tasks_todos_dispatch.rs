//! 职责：`crates/app` 集成测试用例模块 `tasks_todos_dispatch`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! Goal Phase 3A integration tests:
//! - TodoList CRUD, validation, tag/priority filtering, and toggle
//! - Hierarchical Work TaskList with specialist role alias normalization, self/multi-hop cycle guard,
//!   acceptance-criteria evidence gate, reparenting & delete orphan prevention, and bottom-up
//!   ancestor `progress_pct` (0–100%) automatic rollup
//! - Version Milestones idempotent seeding (`v0.1.0`, `v0.2.0`, `v0.3.0`) and SemVer tag validation

use std::sync::Arc;

use app::AppContext;
use app::Command;
use kernel::{RunEvent, TodoItem, TodoPriority, WorkTaskItem, WorkTaskStatus};
use store::VersionMilestone;

fn blank_task(title: &str) -> WorkTaskItem {
    WorkTaskItem {
        id: String::new(),
        parent_id: None,
        title: title.to_string(),
        description: String::new(),
        status: WorkTaskStatus::Todo,
        assigned_role: None,
        tags: Vec::new(),
        acceptance_criteria: Vec::new(),
        evidence_refs: Vec::new(),
        linked_run_id: None,
        progress_pct: 0,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn phase3a_todolist_crud_validation_filtering_and_toggle() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let ctx = AppContext::open_in_memory().expect("in-memory AppContext");
        let sink: Arc<dyn kernel::EventSink> = Arc::new(|_ev: RunEvent| {});

        // Empty title rejected with explicit InvalidInput error
        let empty_err = ctx
            .dispatch(
                Command::SaveTodo {
                    todo: TodoItem {
                        id: String::new(),
                        title: "   ".to_string(),
                        done: false,
                        priority: TodoPriority::Medium,
                        tags: vec![],
                        due_at: None,
                        linked_task_id: None,
                        created_at: String::new(),
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect_err("empty todo title must fail");
        assert!(empty_err.to_string().contains("empty"));

        let t1: TodoItem = serde_json::from_value(
            ctx.dispatch(
                Command::SaveTodo {
                    todo: TodoItem {
                        id: String::new(),
                        title: "Audit Windows CI matrix".to_string(),
                        done: false,
                        priority: TodoPriority::Urgent,
                        tags: vec!["CI".to_string(), "xplat".to_string(), "ci".to_string()],
                        due_at: Some("2026-12-02T09:00:00Z".to_string()),
                        linked_task_id: None,
                        created_at: String::new(),
                        updated_at: String::new(),
                    },
                },
                Arc::clone(&sink),
            )
            .await
            .expect("save t1"),
        )
        .expect("parse t1");
        assert_eq!(t1.tags, vec!["ci".to_string(), "xplat".to_string()]);
        assert_eq!(t1.priority, TodoPriority::Urgent);

        let t2 = ctx
            .save_todo(TodoItem {
                id: String::new(),
                title: "Draft release notes".to_string(),
                done: false,
                priority: TodoPriority::Low,
                tags: vec!["docs".to_string()],
                due_at: None,
                linked_task_id: None,
                created_at: String::new(),
                updated_at: String::new(),
            })
            .expect("save t2");

        // Priority ordering (Urgent before Low) and filtering
        let all = ctx.list_todos(true, None).expect("list all");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, t1.id);
        assert_eq!(all[0].priority, TodoPriority::Urgent);
        assert_eq!(all[1].priority, TodoPriority::Low);

        let docs_only = ctx.list_todos(true, Some("DOCS")).expect("tag filter");
        assert_eq!(docs_only.len(), 1);
        assert_eq!(docs_only[0].id, t2.id);

        // Toggle done via save_todo & filter include_done=false
        let mut t1_update = t1.clone();
        t1_update.done = true;
        let toggled = ctx.save_todo(t1_update).expect("mark t1 done");
        assert!(toggled.done);
        let open_only = ctx.list_todos(false, None).expect("open only");
        assert_eq!(open_only.len(), 1);
        assert_eq!(open_only[0].id, t2.id);

        // Delete
        assert!(ctx.delete_todo(&t1.id).expect("delete t1"));
        assert!(!ctx.delete_todo(&t1.id).expect("delete t1 twice"));
    });
}

#[test]
fn phase3a_hierarchical_tasklist_rollup_cycle_guard_and_acceptance_gate() {
    let ctx = AppContext::open_in_memory().expect("in-memory AppContext");

    // Empty title rejected
    assert!(ctx.save_work_task(blank_task("  ")).is_err());

    // Build 3-level hierarchy: Root -> BranchA (Leaf1, Leaf2), Root -> BranchB (Leaf3)
    let mut root_in = blank_task("Release v0.3.0");
    root_in.assigned_role = Some("开发".to_string());
    root_in.tags = vec!["v0.3.0".to_string(), "Milestone".to_string()];
    let root = ctx.save_work_task(root_in).expect("save root");
    assert_eq!(root.assigned_role.as_deref(), Some("software_engineer"));
    assert_eq!(root.progress_pct, 0);

    // Self-parent rejected
    let mut self_ref = root.clone();
    self_ref.parent_id = Some(root.id.clone());
    assert!(ctx.save_work_task(self_ref).is_err());

    // Missing parent rejected
    let mut orphan = blank_task("Orphan");
    orphan.parent_id = Some("nonexistent-parent".to_string());
    assert!(ctx.save_work_task(orphan).is_err());

    let mut branch_a_in = blank_task("Research Validation");
    branch_a_in.parent_id = Some(root.id.clone());
    branch_a_in.assigned_role = Some("科研专家".to_string());
    let branch_a = ctx.save_work_task(branch_a_in).expect("save branch A");
    assert_eq!(
        branch_a.assigned_role.as_deref(),
        Some("research_scientist")
    );

    let mut branch_b_in = blank_task("Ops Monitoring");
    branch_b_in.parent_id = Some(root.id.clone());
    branch_b_in.assigned_role = Some("运营专家".to_string());
    let branch_b = ctx.save_work_task(branch_b_in).expect("save branch B");
    assert_eq!(
        branch_b.assigned_role.as_deref(),
        Some("operations_specialist")
    );

    let mut leaf1_in = blank_task("Collect primary sources");
    leaf1_in.parent_id = Some(branch_a.id.clone());
    let leaf1 = ctx.save_work_task(leaf1_in).expect("save leaf1");

    let mut leaf2_in = blank_task("Verify citation reproducibility");
    leaf2_in.parent_id = Some(branch_a.id.clone());
    leaf2_in.acceptance_criteria = vec!["Cite verified ref_* evidence".to_string()];
    let leaf2 = ctx.save_work_task(leaf2_in).expect("save leaf2");

    let mut leaf3_in = blank_task("Verify alert latency");
    leaf3_in.parent_id = Some(branch_b.id.clone());
    let leaf3 = ctx.save_work_task(leaf3_in).expect("save leaf3");

    // 1. Mark leaf1 Done -> BranchA rolls up to 50%, Root rolls up to 25%
    let mut leaf1_upd = leaf1.clone();
    leaf1_upd.status = WorkTaskStatus::Done;
    let leaf1_done = ctx.save_work_task(leaf1_upd).expect("leaf1 done");
    assert_eq!(leaf1_done.progress_pct, 100);
    assert_eq!(
        ctx.get_work_task(&branch_a.id)
            .expect("branch A")
            .progress_pct,
        50
    );
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 25);

    // 2. Mark leaf3 Done -> BranchB = 100%, Root = avg(50, 100) = 75%
    let mut leaf3_upd = leaf3.clone();
    leaf3_upd.status = WorkTaskStatus::Done;
    let _leaf3_done = ctx.save_work_task(leaf3_upd).expect("leaf3 done");
    assert_eq!(
        ctx.get_work_task(&branch_b.id)
            .expect("branch B")
            .progress_pct,
        100
    );
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 75);

    // 3. Acceptance-criteria gate: leaf2 cannot be marked Done without evidence
    let mut direct_done = ctx.get_work_task(&leaf2.id).expect("leaf2");
    direct_done.status = WorkTaskStatus::Done;
    let gate_err = ctx
        .save_work_task(direct_done.clone())
        .expect_err("criteria task without evidence must be rejected");
    assert!(gate_err.to_string().contains("evidence"));

    // Supplying real evidence_refs passes gate -> BranchA = 100%, Root = 100%
    direct_done.evidence_refs = vec!["ref_citation_001".to_string()];
    let leaf2_done = ctx
        .save_work_task(direct_done)
        .expect("leaf2 done with evidence");
    assert_eq!(leaf2_done.progress_pct, 100);
    assert_eq!(
        leaf2_done.evidence_refs,
        vec!["ref_citation_001".to_string()]
    );
    assert_eq!(
        ctx.get_work_task(&branch_a.id)
            .expect("branch A")
            .progress_pct,
        100
    );
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 100);

    // 4. Multi-hop cycle guard: Root -> Leaf2 and BranchA -> Leaf1 both rejected
    let mut cycle_root = ctx.get_work_task(&root.id).expect("root");
    cycle_root.parent_id = Some(leaf2.id.clone());
    let cycle_err = ctx
        .save_work_task(cycle_root)
        .expect_err("3-hop cycle must be rejected");
    assert!(cycle_err.to_string().contains("cycle"));

    let mut cycle_branch = ctx.get_work_task(&branch_a.id).expect("branch A");
    cycle_branch.parent_id = Some(leaf1.id.clone());
    assert!(ctx.save_work_task(cycle_branch).is_err());

    // 5. Reparenting updates BOTH old and new parent chains
    let mut extra_in = blank_task("Extra pending check");
    extra_in.parent_id = Some(branch_a.id.clone());
    extra_in.acceptance_criteria = vec!["Manual review".to_string()];
    let mut extra = ctx.save_work_task(extra_in).expect("save extra under A");
    // BranchA has [100, 100, 0] -> round(200/3) = 67%, Root = avg(67, 100) = 84%
    assert_eq!(
        ctx.get_work_task(&branch_a.id)
            .expect("branch A")
            .progress_pct,
        67
    );
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 84);

    // Move `extra` from BranchA to BranchB -> BranchA returns to 100%, BranchB drops to 50%, Root = 75%
    extra.parent_id = Some(branch_b.id.clone());
    let _moved = ctx.save_work_task(extra.clone()).expect("move extra to B");
    assert_eq!(
        ctx.get_work_task(&branch_a.id)
            .expect("branch A")
            .progress_pct,
        100
    );
    assert_eq!(
        ctx.get_work_task(&branch_b.id)
            .expect("branch B")
            .progress_pct,
        50
    );
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 75);

    // Explicit verification evidence ref allows completing acceptance-criteria task
    let mut extra_done = ctx.get_work_task(&extra.id).expect("extra");
    extra_done.status = WorkTaskStatus::Done;
    extra_done.evidence_refs = vec!["verified:explicit".to_string()];
    let extra_verified = ctx
        .save_work_task(extra_done)
        .expect("explicit verification allowed");
    assert_eq!(extra_verified.progress_pct, 100);
    assert_eq!(
        ctx.get_work_task(&branch_b.id)
            .expect("branch B")
            .progress_pct,
        100
    );
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 100);

    // 6. Deleting an intermediate node promotes its children with zero dangling parent_ids
    assert!(ctx.delete_work_task(&branch_a.id).expect("delete branch A"));
    let promoted_leaf1 = ctx.get_work_task(&leaf1.id).expect("leaf1 promoted");
    assert_eq!(promoted_leaf1.parent_id.as_deref(), Some(root.id.as_str()));
    assert_eq!(ctx.get_work_task(&root.id).expect("root").progress_pct, 100);
}

#[test]
fn phase3a_version_milestones_no_hardcoded_seeding_and_semver_validation() {
    let ctx = AppContext::open_in_memory().expect("in-memory AppContext");

    // Item 2.5.4g: Fresh DB must return empty milestones — zero hardcoded milestone copy seeded.
    let first = ctx
        .list_version_milestones()
        .expect("list version milestones on empty DB");
    assert!(
        first.is_empty(),
        "fresh DB must not fabricate hardcoded version milestones, got: {first:?}"
    );

    // Calling again remains empty
    let second = ctx
        .list_version_milestones()
        .expect("second read on empty DB");
    assert!(second.is_empty());

    // Malformed tags rejected
    for bad_tag in ["0.4.0", "latest", "v1.2", "v1.a.0", "v1.2.3.4", "v1.0.0-"] {
        let err = ctx
            .save_version_milestone(VersionMilestone {
                version: "0.4.0".to_string(),
                tag: bad_tag.to_string(),
                title: "Bad tag".to_string(),
                summary: String::new(),
                released_at: String::new(),
                changes: vec![],
            })
            .expect_err(&format!("expected bad tag '{bad_tag}' to be rejected"));
        assert!(err.to_string().contains("Invalid"));
    }

    // Valid SemVer tags accepted (including prerelease)
    let v01 = ctx
        .save_version_milestone(VersionMilestone {
            version: "0.1.0".to_string(),
            tag: "v0.1.0-rc.1".to_string(),
            title: "Recorded Release Note".to_string(),
            summary: "Real persisted release entry".to_string(),
            released_at: String::new(),
            changes: vec![
                "Add mobile compact layout".to_string(),
                "Add mobile compact layout".to_string(), // deduped
            ],
        })
        .expect("save v0.1.0-rc.1");
    assert_eq!(v01.tag, "v0.1.0-rc.1");
    assert_eq!(v01.changes.len(), 1);
    assert!(!v01.released_at.is_empty());

    let after = ctx.list_version_milestones().expect("list after save");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].tag, "v0.1.0-rc.1");
}
