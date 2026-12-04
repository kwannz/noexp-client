//! 职责：处理 `pi` 会话手动压缩（`/compact`）与 `__noexp_bridge_v1__:compaction_event` 桥接回调，保留附件摘要、模板校验与无损分段记录。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::context::compact_conversation_with_model`、`drivers::pi` 与 `super::projector`。
//! 核心不变量/约束：始终通过辅助模型与 `SUMMARIZATION_SYSTEM_PROMPT` 生成结构化摘要；`Plan` 压缩禁用 MCP；RAII 保证任意 `?` 提前退出均发出 `CompactionEnd`；RPC 失败一律销毁 `pi` 租约绝不归还温池。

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

    let segment = compact_conversation_with_model(
        store as &dyn Store,
        model_client,
        &pi_file_tools(),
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

struct CompactionEndGuard {
    sink: Arc<dyn EventSink>,
    conversation_id: String,
    armed: bool,
}

impl CompactionEndGuard {
    fn new(sink: Arc<dyn EventSink>, conversation_id: String) -> Self {
        Self {
            sink,
            conversation_id,
            armed: true,
        }
    }

    fn finish(
        &mut self,
        outcome: CompactionOutcome,
        saved_tokens: Option<u32>,
        err: Option<&AppError>,
    ) {
        if !self.armed {
            return;
        }
        self.armed = false;
        emit_compaction_end(
            &self.sink,
            &self.conversation_id,
            outcome,
            saved_tokens,
            err,
        );
    }
}

impl Drop for CompactionEndGuard {
    fn drop(&mut self) {
        if self.armed {
            self.armed = false;
            emit_compaction_end(
                &self.sink,
                &self.conversation_id,
                CompactionOutcome::Failed,
                None,
                None,
            );
        }
    }
}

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
    let mut end_guard = CompactionEndGuard::new(Arc::clone(&args.sink), conv.id.clone());

    let res = execute_manual_compaction_inner(&args, &conv, &cfg, &mut end_guard).await;
    if let Err(ref err) = res {
        end_guard.finish(map_compaction_err_outcome(err), None, Some(err));
    }
    res
}

async fn execute_manual_compaction_inner(
    args: &CompactConversationArgs<'_>,
    conv: &Conversation,
    cfg: &kernel::GlobalConfig,
    end_guard: &mut CompactionEndGuard,
) -> AppResult<ConversationTreeView> {
    let active_leaf = args
        .store
        .get_active_path_nodes(&conv.id)?
        .last()
        .map(|n| n.id.clone());
    let prep =
        prepare_conversation_pi_session(args.store, args.paths, &conv.id, active_leaf.as_deref())?;
    let profile = sync_managed_agent_dir(
        args.paths,
        args.store,
        cfg,
        &args.proxy.base_url(),
        &[conv.active_model.as_str()],
    )?;
    let (cwd, ws_root) = resolve_compaction_workspace(conv, args.paths);

    let spec = build_launch_spec(LaunchSpecParams {
        paths: args.paths,
        agent_dir_override: Some(profile.agent_dir),
        cwd,
        workspace_root: ws_root,
        session: PiSessionTarget::Persistent {
            session_dir: prep.jsonl_path.parent().map(std::path::Path::to_path_buf),
            session_file: prep.jsonl_path.clone(),
        },
        mode: PermissionMode::Plan,
        model_id: &conv.active_model,
        thinking_level: thinking_level_str(conv.reasoning_effort, false),
        tools: Vec::new(),
        exclude_tools: Vec::new(),
        system_prompt: None,
        append_system_prompts: Vec::new(),
        skills: Vec::new(),
        enable_builtin_mcp: false,
        proxy_port: Some(args.proxy.port()),
        proxy_uds_path: args
            .proxy
            .unix_socket_path()
            .map(std::path::Path::to_path_buf),
    })?;

    let (grant, _proxy_lease, _sideband_rx) = args.proxy.issue_scoped_run_grant(
        PiProxyRunSpec {
            run_id: format!("compact-{}", uuid::Uuid::new_v4().simple()),
            conversation_id: conv.id.clone(),
            prompt_cache_key: Some(conv.id.clone()),
            declared_tools: Vec::new(),
            cancel_rx: Some(args.cancel_rx.clone()),
        },
        net::pi_gateway_proxy::WsLaneKind::Compaction,
    )?;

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

    let lease = args.pool.acquire(&conv.id, spec, Some(bridge)).await?;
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
        if rpc_res.is_ok() {
            lease.release().await;
        } else {
            drop(lease);
        }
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
            end_guard.finish(CompactionOutcome::Compacted, Some(seg.saved_tokens), None);
            args.store.get_tree_view(&conv.id)
        }
        (Err(_rpc_err), None) => {
            drop(lease);
            let mut cancel_rx = args.cancel_rx.clone();
            let seg = compact_conversation_with_model(
                args.store.as_ref() as &dyn Store,
                args.model_client.as_ref(),
                &pi_file_tools(),
                &conv.id,
                args.instructions,
                &mut cancel_rx,
            )
            .await?;
            args.store.export_legacy_conversation_to_jsonl_v3(
                &conv.id,
                &args.paths.sessions_dir,
                true,
            )?;
            end_guard.finish(CompactionOutcome::Compacted, Some(seg.saved_tokens), None);
            args.store.get_tree_view(&conv.id)
        }
        (Ok(_), None) => {
            lease.release().await;
            Err(AppError::Internal(
                "Compaction completed without segment receipt".into(),
            ))
        }
        (Err(_rpc_err), Some(seg)) => {
            drop(lease);
            args.store.export_legacy_conversation_to_jsonl_v3(
                &conv.id,
                &args.paths.sessions_dir,
                true,
            )?;
            end_guard.finish(CompactionOutcome::Compacted, Some(seg.saved_tokens), None);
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
                session_dir: session_file.parent().map(std::path::Path::to_path_buf),
                session_file,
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
            proxy_port: Some(18080),
            proxy_uds_path: None,
        })
        .expect("spec");

        assert!(spec.sandbox.read_only_workspace);
        assert!(!spec.sandbox.allow_outbound_network);
        assert!(!spec.sandbox.allow_unsandboxed);
        assert_eq!(spec.cwd, paths.scratch_workspace_dir);
    }
}
