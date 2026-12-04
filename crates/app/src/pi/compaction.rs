//! 职责：处理 `pi` 会话手动压缩（`/compact`）与 `__noexp_bridge_v1__:compaction_event` 桥接回调，保留附件摘要、模板校验与无损分段记录。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::context::compact_conversation_with_model`、`drivers::pi` 与 `super::projector`。
//! 核心不变量/约束：始终通过辅助模型 `DEFAULT_MODEL_ID` 与 `SUMMARIZATION_SYSTEM_PROMPT` 生成结构化摘要，零静默字符截断，并在 `CompactionEnd` 前完成 JSONL v3 与 SQLite 游标落盘。

use std::sync::Arc;
use std::time::Duration;

use core::context::{compact_conversation_with_model, FileTools};
use drivers::pi::{PiBridgeHandler, PiProcessPool, PiSessionTarget};
use kernel::pi::{BeforeToolCallDecision, PiBridgeOp, PiBuiltinTool, PiProxyTokenGrant};
use kernel::{
    AppError, AppResult, CompactionEndPayload, CompactionOutcome, CompactionReason,
    CompactionSegment, CompactionStartPayload, Conversation, ConversationTreeView, EventSink,
    ModelClient, PermissionMode, RunEvent, Store,
};
use net::{PiGatewayProxy, PiProxyRunSpec};
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::{watch, Mutex};

use super::config::{
    build_launch_spec, sync_managed_agent_dir, thinking_level_str, LaunchSpecParams, PiRuntimePaths,
};
use super::projector::{prepare_conversation_pi_session, project_compaction_tail};

pub fn pi_file_tools() -> FileTools {
    FileTools {
        read: PiBuiltinTool::Read.as_str(),
        write: PiBuiltinTool::Write.as_str(),
        edit: PiBuiltinTool::Edit.as_str(),
    }
}

/// Executes model-backed summarization for `__noexp_bridge_v1__:compaction_event` and returns the
/// persisted `CompactionSegment` plus the JSON payload expected by `sidecar/pi-extension/noexp.ts`.
pub async fn run_bridge_compaction(
    store: &SqliteStore,
    model_client: &dyn ModelClient,
    conversation_id: &str,
    payload: &Value,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<(CompactionSegment, Value)> {
    let custom_instructions = payload
        .get("customInstructions")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first_kept_entry_id = payload
        .get("firstKeptEntryId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let file_tools = pi_file_tools();
    let segment = compact_conversation_with_model(
        store as &dyn Store,
        model_client,
        &file_tools,
        conversation_id,
        custom_instructions,
        cancel_rx,
    )
    .await?;

    let response = json!({
        "compaction": {
            "summary": segment.summary_text,
            "firstKeptEntryId": first_kept_entry_id,
            "tokensBefore": segment.original_tokens,
        }
    });
    Ok((segment, response))
}

pub struct CompactConversationArgs<'a> {
    pub store: &'a Arc<SqliteStore>,
    pub model_client: &'a Arc<dyn ModelClient>,
    pub pool: &'a PiProcessPool,
    pub proxy: &'a PiGatewayProxy,
    pub paths: &'a PiRuntimePaths,
    pub conversation_id: &'a str,
    pub instructions: Option<&'a str>,
    pub cancel_rx: watch::Receiver<bool>,
    pub sink: Arc<dyn EventSink>,
}

/// Runs manual `/compact [instructions]` end-to-end through `pi --mode rpc` `compact` + `noexp.ts`
/// `session_before_compact` hook, keeping Tier-1 JSONL v3 and Tier-2 SQLite 100% synchronized.
pub async fn execute_manual_compaction(
    args: CompactConversationArgs<'_>,
) -> AppResult<ConversationTreeView> {
    let conv = args.store.get_conversation(args.conversation_id)?;
    super::side_chat::verify_side_chat_compaction_allowed(args.store, &conv)?;
    let cfg = args.store.get_config()?;

    args.sink
        .emit(RunEvent::CompactionStart(CompactionStartPayload {
            conversation_id: conv.id.clone(),
            run_id: None,
            reason: CompactionReason::Manual,
            will_retry: false,
        }));

    let active_leaf = args
        .store
        .get_active_path_nodes(&conv.id)?
        .last()
        .map(|n| n.id.clone());
    let prep =
        prepare_conversation_pi_session(args.store, args.paths, &conv.id, active_leaf.as_deref())?;

    let has_mcp = sync_managed_agent_dir(
        args.paths,
        args.store,
        &cfg,
        &args.proxy.base_url(),
        &[conv.active_model.as_str()],
    )?;

    let (cwd, ws_root) = resolve_compaction_workspace(&conv, args.paths);

    let spec = build_launch_spec(LaunchSpecParams {
        paths: args.paths,
        agent_dir_override: None,
        cwd,
        workspace_root: ws_root,
        session: PiSessionTarget::Persistent {
            session_file: prep.jsonl_path.clone(),
            session_dir: Some(args.paths.sessions_dir.clone()),
        },
        mode: PermissionMode::Plan,
        model_id: &conv.active_model,
        thinking_level: thinking_level_str(conv.reasoning_effort, false),
        tools: Vec::new(),
        exclude_tools: Vec::new(),
        system_prompt: None,
        append_system_prompts: Vec::new(),
        skills: Vec::new(),
        enable_builtin_mcp: has_mcp,
        proxy_port: args.proxy.port(),
    })?;

    let (grant, _proxy_lease, _sideband_rx) = args.proxy.issue_run_grant(PiProxyRunSpec {
        run_id: format!("compact-{}", uuid::Uuid::new_v4().simple()),
        conversation_id: conv.id.clone(),
        prompt_cache_key: Some(conv.id.clone()),
        declared_tools: Vec::new(),
        cancel_rx: Some(args.cancel_rx.clone()),
    })?;

    let saved_segment: Arc<Mutex<Option<CompactionSegment>>> = Arc::new(Mutex::new(None));
    let bridge_err: Arc<Mutex<Option<AppError>>> = Arc::new(Mutex::new(None));

    let seg_slot = Arc::clone(&saved_segment);
    let err_slot = Arc::clone(&bridge_err);
    let store_b = Arc::clone(args.store);
    let mc_b = Arc::clone(args.model_client);
    let cid_b = conv.id.clone();
    let cancel_b = args.cancel_rx.clone();
    let grant_b = grant.clone();

    let bridge: PiBridgeHandler = Arc::new(move |req| {
        let seg_slot = Arc::clone(&seg_slot);
        let err_slot = Arc::clone(&err_slot);
        let store_b = Arc::clone(&store_b);
        let mc_b = Arc::clone(&mc_b);
        let cid_b = cid_b.clone();
        let mut cancel_rx = cancel_b.clone();
        let grant_b = grant_b.clone();
        Box::pin(async move {
            match req.op {
                PiBridgeOp::Hello => Ok(json!({ "ok": true, "protocol": "v1" })),
                PiBridgeOp::GetProxyToken => Ok(serde_json::to_value(PiProxyTokenGrant {
                    token: grant_b.token,
                    base_url: grant_b.base_url,
                    run_id: grant_b.run_id,
                })?),
                PiBridgeOp::CompactionEvent => {
                    match run_bridge_compaction(
                        store_b.as_ref(),
                        mc_b.as_ref(),
                        &cid_b,
                        &req.envelope.payload,
                        &mut cancel_rx,
                    )
                    .await
                    {
                        Ok((seg, val)) => {
                            *seg_slot.lock().await = Some(seg);
                            Ok(val)
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            *err_slot.lock().await = Some(err);
                            Ok(json!({ "cancel": true, "error": msg }))
                        }
                    }
                }
                _ => Ok(serde_json::to_value(BeforeToolCallDecision::default())?),
            }
        })
    });

    let lease = match args.pool.acquire(&conv.id, spec, Some(bridge)).await {
        Ok(l) => l,
        Err(err) => {
            emit_compaction_end(
                &args.sink,
                &conv.id,
                CompactionOutcome::Failed,
                None,
                Some(&err),
            );
            return Err(err);
        }
    };

    if prep.reloaded_from_sqlite && lease.reused_warm() {
        let _switched = lease
            .process()
            .switch_session(&prep.jsonl_path, Duration::from_secs(5))
            .await;
    }

    let mut cmd_payload = serde_json::Map::new();
    if let Some(ins) = args.instructions.map(str::trim).filter(|s| !s.is_empty()) {
        cmd_payload.insert(
            "customInstructions".to_string(),
            Value::String(ins.to_string()),
        );
    }

    let rpc_res = lease
        .process()
        .send_command(
            "compact",
            Value::Object(cmd_payload),
            Duration::from_secs(120),
        )
        .await;

    let captured_err = bridge_err.lock().await.take();
    let captured_seg = saved_segment.lock().await.take();

    if let Some(err) = captured_err {
        lease.release().await;
        let outcome = map_compaction_err_outcome(&err);
        emit_compaction_end(&args.sink, &conv.id, outcome, None, Some(&err));
        return Err(err);
    }

    match (rpc_res, captured_seg) {
        (Ok(_), Some(seg)) => {
            project_compaction_tail(
                args.store,
                &conv.id,
                &prep.session_id,
                &prep.jsonl_path,
                prep.offset_before_turn,
                &seg.id,
            )?;
            let _switched = lease
                .process()
                .switch_session(&prep.jsonl_path, Duration::from_secs(5))
                .await;
            lease.release().await;
            emit_compaction_end(
                &args.sink,
                &conv.id,
                CompactionOutcome::Compacted,
                Some(seg.saved_tokens),
                None,
            );
            args.store.get_tree_view(&conv.id)
        }
        (Err(rpc_err), None) => {
            // If `pi` rejected `compact` before `session_before_compact` (e.g. <= 1 message or custom cut),
            // run `compact_conversation_with_model` directly so `CTX-026` / split-turn semantics stay exact
            // and export the resulting segment atomically into `.jsonl`.
            let mut cancel_rx = args.cancel_rx.clone();
            let file_tools = pi_file_tools();
            match compact_conversation_with_model(
                args.store.as_ref() as &dyn Store,
                args.model_client.as_ref(),
                &file_tools,
                &conv.id,
                args.instructions,
                &mut cancel_rx,
            )
            .await
            {
                Ok(seg) => {
                    args.store.export_legacy_conversation_to_jsonl_v3(
                        &conv.id,
                        &args.paths.sessions_dir,
                        true,
                    )?;
                    let _switched = lease
                        .process()
                        .switch_session(&prep.jsonl_path, Duration::from_secs(5))
                        .await;
                    lease.release().await;
                    emit_compaction_end(
                        &args.sink,
                        &conv.id,
                        CompactionOutcome::Compacted,
                        Some(seg.saved_tokens),
                        None,
                    );
                    args.store.get_tree_view(&conv.id)
                }
                Err(err) => {
                    lease.release().await;
                    let _rpc_note = rpc_err;
                    let outcome = map_compaction_err_outcome(&err);
                    emit_compaction_end(&args.sink, &conv.id, outcome, None, Some(&err));
                    Err(err)
                }
            }
        }
        (Ok(_), None) => {
            lease.release().await;
            let err = AppError::Internal("Compaction completed without segment receipt".into());
            emit_compaction_end(
                &args.sink,
                &conv.id,
                CompactionOutcome::Failed,
                None,
                Some(&err),
            );
            Err(err)
        }
        (Err(rpc_err), Some(seg)) => {
            args.store.export_legacy_conversation_to_jsonl_v3(
                &conv.id,
                &args.paths.sessions_dir,
                true,
            )?;
            let _switched = lease
                .process()
                .switch_session(&prep.jsonl_path, Duration::from_secs(5))
                .await;
            lease.release().await;
            let _rpc_note = rpc_err;
            emit_compaction_end(
                &args.sink,
                &conv.id,
                CompactionOutcome::Compacted,
                Some(seg.saved_tokens),
                None,
            );
            args.store.get_tree_view(&conv.id)
        }
    }
}

fn map_compaction_err_outcome(err: &AppError) -> CompactionOutcome {
    if matches!(err, AppError::Cancelled(_)) {
        CompactionOutcome::Cancelled
    } else if err.to_string().contains("Nothing to compact") {
        CompactionOutcome::NothingToCompact
    } else {
        CompactionOutcome::Failed
    }
}

fn resolve_compaction_workspace(
    conv: &Conversation,
    paths: &PiRuntimePaths,
) -> (std::path::PathBuf, Option<std::path::PathBuf>) {
    let ws_root = conv
        .worktree_path
        .as_deref()
        .or(conv.workspace_root.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from);
    let cwd = ws_root
        .clone()
        .unwrap_or_else(|| paths.scratch_workspace_dir.clone());
    (cwd, ws_root)
}

fn emit_compaction_end(
    sink: &Arc<dyn EventSink>,
    conversation_id: &str,
    outcome: CompactionOutcome,
    saved_tokens: Option<u32>,
    err: Option<&AppError>,
) {
    sink.emit(RunEvent::CompactionEnd(CompactionEndPayload {
        conversation_id: conversation_id.to_string(),
        run_id: None,
        reason: CompactionReason::Manual,
        outcome,
        saved_tokens,
        will_retry: false,
        error_code: err.map(|e| e.code().to_string()),
        message: err.map(ToString::to_string),
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use store::{SecretBackendMode, SqliteStore};

    #[test]
    fn unbound_compaction_uses_scratch_dir_never_data_dir_and_enforces_plan_mode() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let paths = PiRuntimePaths::from_data_dir(tmp.path());
        paths.ensure_dirs().expect("ensure dirs");
        let store =
            SqliteStore::open_with_secret_mode(tmp.path().join("c.db"), SecretBackendMode::File)
                .expect("store");
        let conv = store
            .create_conversation(Some("Unbound".into()), None, None)
            .expect("conv");

        let (cwd, ws_root) = resolve_compaction_workspace(&conv, &paths);
        assert_eq!(cwd, paths.scratch_workspace_dir);
        assert_ne!(cwd, paths.data_dir);
        assert!(ws_root.is_none());

        let session_file = paths.conversation_session_path(&conv.id);
        let spec = build_launch_spec(LaunchSpecParams {
            paths: &paths,
            agent_dir_override: None,
            cwd,
            workspace_root: ws_root,
            session: PiSessionTarget::Persistent {
                session_file,
                session_dir: Some(paths.sessions_dir.clone()),
            },
            mode: PermissionMode::Plan,
            model_id: &conv.active_model,
            thinking_level: "off",
            tools: Vec::new(),
            exclude_tools: Vec::new(),
            system_prompt: None,
            append_system_prompts: Vec::new(),
            skills: Vec::new(),
            enable_builtin_mcp: false,
            proxy_port: 18080,
        })
        .expect("spec");

        assert!(spec.sandbox.read_only_workspace);
        assert!(!spec.sandbox.allow_outbound_network);
        assert!(!spec.sandbox.allow_unsandboxed);
        assert_eq!(spec.cwd, paths.scratch_workspace_dir);
    }
}
