//! CREAO-12: an approved plan runs through the conversation's own agent, and only the reviewed
//! revision can start that run, once. Real SQLite file, real `RunEngine`, loopback Responses
//! gateway over a real socket.

use std::sync::Arc;
use std::time::Duration;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use app::{AppContext, Command};
use kernel::{Conversation, RunEvent, WorkflowPlanStep, WorkflowStage, WorkflowState};
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify};

fn step(id: &str, title: &str, done: bool, verify: Option<&str>) -> WorkflowPlanStep {
    WorkflowPlanStep {
        id: id.into(),
        title: title.into(),
        done,
        verify_cmd: verify.map(Into::into),
        ..Default::default()
    }
}

/// The text of the last user item the gateway received.
fn last_user_text(body: &Value) -> String {
    body["input"]
        .as_array()
        .expect("Responses input")
        .iter()
        .rev()
        .find(|item| item["role"] == "user")
        .expect("a user item")["content"]
        .to_string()
}

async fn submit(ctx: &AppContext, conversation_id: &str, revision: &str) -> Result<Value, String> {
    // The wire shape the frontend sends.
    let command: Command = serde_json::from_value(json!({"cmd": "run_approved_workflow", "args": {
        "conversationId": conversation_id, "expectedUpdatedAt": revision
    }}))
    .expect("run_approved_workflow command");
    ctx.dispatch(command, Arc::new(|_ev: RunEvent| {}))
        .await
        .map_err(|err| err.to_string())
}

async fn approve(
    ctx: &AppContext,
    conversation_id: &str,
    revision: &str,
) -> Result<WorkflowState, String> {
    let command: Command = serde_json::from_value(json!({"cmd": "approve_workflow_plan", "args": {
        "conversationId": conversation_id, "expectedUpdatedAt": revision
    }}))
    .expect("approve_workflow_plan command");
    ctx.dispatch(command, Arc::new(|_ev: RunEvent| {}))
        .await
        .map(|value| serde_json::from_value(value).expect("workflow state"))
        .map_err(|err| err.to_string())
}

#[test]
fn only_the_reviewed_revision_starts_one_tracked_cancellable_run() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ctx = support::context(
            dir.path(),
            listener.local_addr().unwrap(),
            "temporary-test-value",
        );
        let (body_tx, mut body_rx) = mpsc::unbounded_channel::<Value>();
        let release = Arc::new(Notify::new());
        let release_gw = Arc::clone(&release);
        let gateway = responses::routed(listener, 1, move |body, _index| {
            let (body_tx, release) = (body_tx.clone(), Arc::clone(&release_gw));
            async move {
                body_tx.send(body).expect("hand over the request");
                release.notified().await;
                responses::streamed("r-plan", "", &["done"], None)
            }
        });

        let conv: Conversation = serde_json::from_value(
            ctx.dispatch(
                Command::CreateConversation {
                    title: Some("Plan".into()),
                    active_model: None,
                    skill_id: None,
                    workspace_root: None,
                },
                Arc::new(|_ev: RunEvent| {}),
            )
            .await
            .unwrap(),
        )
        .unwrap();
        let mut draft = ctx.get_workflow_state(&conv.id).unwrap();
        draft.summary = "Update keyboard navigation.".into();
        draft.steps = vec![
            step(
                "one",
                "Focus the opener",
                false,
                Some("echo deferred-verification-marker"),
            ),
            step("two", "Already shipped part", true, None),
        ];
        let draft = ctx.save_workflow_plan(draft).unwrap();
        assert_eq!(draft.stage, WorkflowStage::AwaitingApproval);

        // Not approved yet: nothing runs.
        assert!(submit(&ctx, &conv.id, &draft.updated_at).await.is_err());
        let approved = approve(&ctx, &conv.id, &draft.updated_at).await.unwrap();
        assert_eq!(approved.stage, WorkflowStage::Execute);
        // The revision from before approval is stale.
        assert!(submit(&ctx, &conv.id, &draft.updated_at).await.is_err());

        // Editing an approved plan sends it back to review; the old approval no longer runs.
        let mut changed = approved.clone();
        changed.steps[0].title = "Restore focus on close".into();
        let edited = ctx.save_workflow_plan(changed).unwrap();
        assert_eq!(edited.stage, WorkflowStage::AwaitingApproval);
        assert!(submit(&ctx, &conv.id, &approved.updated_at).await.is_err());
        assert!(ctx
            .get_conversation_tree(&conv.id)
            .unwrap()
            .active_path
            .is_empty());
        // Approving with a stale revision is refused too.
        assert!(approve(&ctx, &conv.id, &draft.updated_at).await.is_err());
        let approved = approve(&ctx, &conv.id, &edited.updated_at).await.unwrap();

        // Two clicks at once start exactly one run.
        let (a, b) = tokio::join!(
            submit(&ctx, &conv.id, &approved.updated_at),
            submit(&ctx, &conv.id, &approved.updated_at)
        );
        assert_ne!(a.is_ok(), b.is_ok(), "{a:?} / {b:?}");
        let started = a.or(b).unwrap();
        let run_id = started["runId"].as_str().expect("run id").to_string();
        let dispatched = ctx.get_workflow_state(&conv.id).unwrap();
        assert_eq!(dispatched.stage, WorkflowStage::Dispatched);

        let body = tokio::time::timeout(Duration::from_secs(10), body_rx.recv())
            .await
            .expect("the gateway receives the run")
            .unwrap();
        let user = last_user_text(&body);
        assert!(user.contains("Update keyboard navigation."), "{user}");
        assert!(user.contains("Restore focus on close"), "{user}");
        assert!(
            !user.contains("Already shipped part"),
            "finished steps are not sent: {user}"
        );
        assert!(
            !user.contains("deferred-verification-marker"),
            "verification stays separate: {user}"
        );
        assert!(
            body.to_string().contains("[ACTIVE APPROVED PLAN]"),
            "the run sees the plan"
        );

        // The run is tracked; while it runs, a re-approved plan cannot start a second one.
        assert!(ctx
            .list_background_tasks()
            .unwrap()
            .iter()
            .any(|t| t.run_id.as_deref() == Some(run_id.as_str())));
        let again: Command =
            serde_json::from_value(json!({"cmd": "advance_workflow_stage", "args": {
                "conversationId": conv.id, "stage": "awaiting_approval"
            }}))
            .unwrap();
        ctx.dispatch(again, Arc::new(|_ev: RunEvent| {}))
            .await
            .unwrap();
        let reapproved = approve(
            &ctx,
            &conv.id,
            &ctx.get_workflow_state(&conv.id).unwrap().updated_at,
        )
        .await
        .unwrap();
        let busy = submit(&ctx, &conv.id, &reapproved.updated_at)
            .await
            .unwrap_err();
        assert!(busy.contains("active reply"), "{busy}");
        assert_eq!(
            ctx.get_workflow_state(&conv.id).unwrap().stage,
            WorkflowStage::Execute
        );

        assert!(ctx.cancel_run(&run_id));
        release.notify_one();
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let traces = ctx.get_run_trace(Some(&run_id), None, Some(200)).unwrap();
                if traces.iter().any(|e| e.phase == "cancelled") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the run reports cancelled");
        gateway.await.unwrap();

        // Grounding evidence written from a stale copy never rewrites the reviewed plan.
        let mut stale = draft.clone();
        stale.read_files.push("navigation.ts".into());
        ctx.store.save_workflow_evidence(&stale).unwrap();
        let persisted = ctx.get_workflow_state(&conv.id).unwrap();
        assert_eq!(persisted.stage, WorkflowStage::Execute);
        assert_eq!(persisted.steps[0].title, "Restore focus on close");
        assert_eq!(persisted.updated_at, reapproved.updated_at);
        assert!(persisted.read_files.contains(&"navigation.ts".into()));
    });
}

#[test]
fn a_dispatched_plan_cannot_be_jumped_back_to_execute_without_review() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ctx = support::context(
            dir.path(),
            listener.local_addr().unwrap(),
            "temporary-test-value",
        );
        let (_requests, gateway) =
            responses::scripted(listener, vec![responses::streamed("r1", "", &["ok"], None)]);
        let conv = ctx
            .create_conversation(Some("Plan".into()), None, None)
            .unwrap();
        let mut draft = ctx.get_workflow_state(&conv.id).unwrap();
        draft.summary = "Only a summary, no steps.".into();
        let draft = ctx.save_workflow_plan(draft).unwrap();
        let approved = approve(&ctx, &conv.id, &draft.updated_at).await.unwrap();
        let started = submit(&ctx, &conv.id, &approved.updated_at).await;
        assert!(started.is_ok(), "{started:?}");
        gateway.await.unwrap();
        for stage in ["execute", "dispatched"] {
            let command: Command =
                serde_json::from_value(json!({"cmd": "advance_workflow_stage", "args": {
                    "conversationId": conv.id, "stage": stage
                }}))
                .unwrap();
            assert!(
                ctx.dispatch(command, Arc::new(|_ev: RunEvent| {}))
                    .await
                    .is_err(),
                "{stage}"
            );
        }
        // A run that cannot start (the chat's model was retired from the gateway's directory)
        // returns the plan to approved, says why, and adds nothing to the chat.
        let retired = ctx
            .create_conversation(Some("Retired".into()), None, None)
            .unwrap();
        ctx.store
            .update_conversation_meta(&retired.id, None, Some("retired-model"), None, None)
            .unwrap();
        let mut plan = ctx.get_workflow_state(&retired.id).unwrap();
        plan.summary = "Run on a retired model.".into();
        let plan = ctx.save_workflow_plan(plan).unwrap();
        let approved = approve(&ctx, &retired.id, &plan.updated_at).await.unwrap();
        let refused = submit(&ctx, &retired.id, &approved.updated_at)
            .await
            .unwrap_err();
        assert!(refused.contains("retired-model"), "{refused}");
        let back = ctx.get_workflow_state(&retired.id).unwrap();
        assert_eq!(back.stage, WorkflowStage::Execute);
        assert!(ctx
            .get_conversation_tree(&retired.id)
            .unwrap()
            .active_path
            .is_empty());
        // The restored revision is the one to run next.
        assert!(submit(&ctx, &retired.id, &approved.updated_at)
            .await
            .is_err());
        assert_ne!(back.updated_at, approved.updated_at);
        // An empty plan cannot be approved.
        let other = ctx
            .create_conversation(Some("Empty".into()), None, None)
            .unwrap();
        let empty = ctx.get_workflow_state(&other.id).unwrap();
        let empty = ctx.save_workflow_plan(empty).unwrap();
        assert!(approve(&ctx, &other.id, &empty.updated_at).await.is_err());
    });
}
