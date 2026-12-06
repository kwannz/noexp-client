//! 职责：处理 `pi` 会话手动压缩（`/compact`）与 `__noexp_bridge_v1__:compaction_event` 桥接回调，保留附件摘要、模板校验与无损分段记录。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `core::context::compact_conversation_with_model`、`drivers::pi`、`super::runner` 与 `super::projector`。
//! 核心不变量/约束：始终通过辅助模型与 `SUMMARIZATION_SYSTEM_PROMPT` 生成结构化摘要；`Plan` 压缩禁用 MCP；RAII 保证任意 `?` 提前退出均发出 `CompactionEnd`；RPC 失败一律销毁 `pi` 租约绝不归还温池。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use core::context::compact_conversation_with_model;
use drivers::pi::{PiBridgeHandler, PiSessionTarget};
use kernel::pi::{BeforeToolCallDecision, PiBridgeOp, PiProxyTokenGrant};
use kernel::{
    AppError, AppResult, CompactionEndPayload, CompactionOutcome, CompactionReason,
    CompactionSegment, CompactionStartPayload, ConversationTreeView, EventSink, ModelClient,
    PermissionMode, RunEvent, Store,
};
use net::PiProxyRunSpec;
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::{watch, Mutex};

use super::config::thinking_level_str;
use super::projector::{prepare_conversation_pi_session, project_compaction_tail};
use super::runner::{active_leaf_id, resolve_workspace_cwd, PiLaunchOpts};
use super::runtime::PiRuntime;

pub async fn run_bridge_compaction(
    store: &SqliteStore,
    model_client: &dyn ModelClient,
    conversation_id: &str,
    payload: &Value,
    cancel_rx: &mut watch::Receiver<bool>,
) -> AppResult<(CompactionSegment, Value)> {
    let custom = payload
        .get("customInstructions")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let first_kept = payload
        .get("firstKeptEntryId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let seg = compact_conversation_with_model(
        store as &dyn Store,
        model_client,
        conversation_id,
        custom,
        cancel_rx,
    )
    .await?;
    let val = json!({ "compaction": { "summary": &seg.summary_text, "firstKeptEntryId": first_kept, "tokensBefore": seg.original_tokens } });
    Ok((seg, val))
}

struct CompactionEndGuard {
    sink: Arc<dyn EventSink>,
    conversation_id: String,
    armed: bool,
}

impl CompactionEndGuard {
    fn finish(
        &mut self,
        outcome: CompactionOutcome,
        saved_tokens: Option<u32>,
        err: Option<&AppError>,
    ) {
        if std::mem::replace(&mut self.armed, false) {
            self.sink
                .emit(RunEvent::CompactionEnd(CompactionEndPayload {
                    conversation_id: self.conversation_id.clone(),
                    run_id: None,
                    reason: CompactionReason::Manual,
                    outcome,
                    saved_tokens,
                    will_retry: false,
                    error_code: err.map(|e| e.code().to_string()),
                    message: err.map(ToString::to_string),
                }));
        }
    }
}

impl Drop for CompactionEndGuard {
    fn drop(&mut self) {
        self.finish(CompactionOutcome::Failed, None, None);
    }
}

impl PiRuntime {
    pub(super) async fn execute_manual_compaction(
        &self,
        conversation_id: &str,
        instructions: Option<&str>,
        cancel_rx: watch::Receiver<bool>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<ConversationTreeView> {
        let store = self.store();
        let conv = store.get_conversation(conversation_id)?;
        super::side_chat::verify_side_chat_compaction_allowed(store, &conv)?;
        let cfg = store.get_config()?;

        sink.emit(RunEvent::CompactionStart(CompactionStartPayload {
            conversation_id: conv.id.clone(),
            run_id: None,
            reason: CompactionReason::Manual,
            will_retry: false,
        }));
        let mut end_guard = CompactionEndGuard {
            sink,
            conversation_id: conv.id.clone(),
            armed: true,
        };

        let res: AppResult<(ConversationTreeView, u32)> = async {
            let proxy = self.ensure_proxy().await?;
            let leaf = active_leaf_id(store, &conv)?;
            let prep =
                prepare_conversation_pi_session(store, self.paths(), &conv.id, leaf.as_deref())?;
            let (cwd, ws_root) = resolve_workspace_cwd(&conv, self.paths());
            let compaction_model = if kernel::ModelKind::infer(&conv.active_model)
                == Some(kernel::ModelKind::Chat)
            {
                conv.active_model.as_str()
            } else if kernel::ModelKind::infer(&cfg.default_model) == Some(kernel::ModelKind::Chat)
            {
                cfg.default_model.as_str()
            } else {
                kernel::DEFAULT_MODEL_ID
            };
            let (_, spec) = self.build_pi_launch(PiLaunchOpts {
                cfg: &cfg,
                proxy,
                model_id: compaction_model,
                thinking_level: thinking_level_str(conv.reasoning_effort, false),
                session: PiSessionTarget::Persistent {
                    session_dir: prep.jsonl_path.parent().map(PathBuf::from),
                    session_file: prep.jsonl_path.clone(),
                },
                mode: PermissionMode::Plan,
                cwd,
                workspace_root: ws_root,
                append_system_prompts: Vec::new(),
                exclude_tools: Vec::new(),
                skills: Vec::new(),
                allow_mcp: false,
            })?;

            let (grant, _proxy_lease, _sideband_rx) = proxy.issue_scoped_run_grant(
                PiProxyRunSpec {
                    run_id: format!("compact-{}", uuid::Uuid::new_v4().simple()),
                    conversation_id: conv.id.clone(),
                    prompt_cache_key: Some(conv.id.clone()),
                    declared_tools: Vec::new(),
                    cancel_rx: Some(cancel_rx.clone()),
                },
                net::pi_gateway_proxy::WsLaneKind::Compaction,
            )?;

            let saved_seg: Arc<Mutex<Option<CompactionSegment>>> = Arc::new(Mutex::new(None));
            let bridge_err: Arc<Mutex<Option<AppError>>> = Arc::new(Mutex::new(None));
            let (seg_c, err_c) = (Arc::clone(&saved_seg), Arc::clone(&bridge_err));
            let (store_b, mc_b, cid_b, cancel_b) = (
                Arc::clone(store),
                Arc::clone(&self.inner.model_client_dyn),
                conv.id.clone(),
                cancel_rx.clone(),
            );

            let bridge: PiBridgeHandler = Arc::new(move |req| {
                let (seg_c, err_c) = (Arc::clone(&seg_c), Arc::clone(&err_c));
                let (store_b, mc_b, cid_b) =
                    (Arc::clone(&store_b), Arc::clone(&mc_b), cid_b.clone());
                let (mut crx, grant_b) = (cancel_b.clone(), grant.clone());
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
                                &mut crx,
                            )
                            .await
                            {
                                Ok((seg, val)) => {
                                    *seg_c.lock().await = Some(seg);
                                    Ok(val)
                                }
                                Err(err) => {
                                    let msg = err.to_string();
                                    *err_c.lock().await = Some(err);
                                    Ok(json!({ "cancel": true, "error": msg }))
                                }
                            }
                        }
                        _ => Ok(serde_json::to_value(BeforeToolCallDecision::default())?),
                    }
                })
            });

            let lease = self
                .inner
                .pool
                .acquire(&conv.id, spec, Some(bridge))
                .await?;
            if prep.reloaded_from_sqlite && lease.reused_warm() {
                let _sw = lease
                    .process()
                    .switch_session(&prep.jsonl_path, Duration::from_secs(5))
                    .await;
            }

            let payload = instructions
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map_or_else(|| json!({}), |ins| json!({ "customInstructions": ins }));
            let rpc_res = lease
                .process()
                .send_command("compact", payload, Duration::from_secs(120))
                .await;

            if let Some(err) = bridge_err.lock().await.take() {
                if rpc_res.is_ok() {
                    lease.release().await;
                } else {
                    drop(lease);
                }
                return Err(err);
            }

            let seg_opt = saved_seg.lock().await.take();
            match (rpc_res, seg_opt) {
                (Ok(_), Some(seg)) => {
                    project_compaction_tail(
                        store,
                        &conv.id,
                        &prep.session_id,
                        &prep.jsonl_path,
                        prep.offset_before_turn,
                        &seg.id,
                    )?;
                    let _sw = lease
                        .process()
                        .switch_session(&prep.jsonl_path, Duration::from_secs(5))
                        .await;
                    lease.release().await;
                    Ok((store.get_tree_view(&conv.id)?, seg.saved_tokens))
                }
                (Err(_), maybe_seg) => {
                    drop(lease);
                    let seg = match maybe_seg {
                        Some(s) => s,
                        None => {
                            let mut crx = cancel_rx.clone();
                            compact_conversation_with_model(
                                store.as_ref() as &dyn Store,
                                self.model_client(),
                                &conv.id,
                                instructions,
                                &mut crx,
                            )
                            .await?
                        }
                    };
                    store.export_legacy_conversation_to_jsonl_v3(
                        &conv.id,
                        &self.paths().sessions_dir,
                        true,
                    )?;
                    Ok((store.get_tree_view(&conv.id)?, seg.saved_tokens))
                }
                (Ok(_), None) => {
                    lease.release().await;
                    Err(AppError::Internal(
                        "Compaction completed without segment receipt".into(),
                    ))
                }
            }
        }
        .await;

        match res {
            Ok((view, saved)) => {
                end_guard.finish(CompactionOutcome::Compacted, Some(saved), None);
                Ok(view)
            }
            Err(err) => {
                let outcome = if matches!(err, AppError::Cancelled(_)) {
                    CompactionOutcome::Cancelled
                } else if err.to_string().contains("Nothing to compact") {
                    CompactionOutcome::NothingToCompact
                } else {
                    CompactionOutcome::Failed
                };
                end_guard.finish(outcome, None, Some(&err));
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::{build_launch_spec, LaunchSpecParams, PiRuntimePaths};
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

        let (cwd, ws_root) = resolve_workspace_cwd(&conv, &paths);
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
                session_dir: session_file.parent().map(PathBuf::from),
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
