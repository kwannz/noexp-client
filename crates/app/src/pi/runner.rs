//! 职责：提炼 `crates/app/src/pi` 根回合、子代理、群聊、Fanout 与压缩共享的受控启动配置、桥接上下文构造、并行扇出、辅助流调用与记忆蒸馏原语。
//! 边界与依赖：位于 `crates/app/src/pi` 内部，复用 `super::config`、`super::bridge`、`drivers::pi`、`net::pi_gateway_proxy`、`core::context` 与 `store::SqliteStore`。
//! 核心不变量/约束：统一透传 `proxy.port()` 与 Linux `Plan` UDS `proxy_uds_path`；未绑定工作区一律落入隔离 `scratch_workspace_dir` 绝不暴露 `data_dir`。

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use core::context::{auto_distill_pure_user_memories, DistillableTurn};
use drivers::pi::{PiLaunchSpec, PiSessionTarget};
use kernel::pi::PiProxyTokenGrant;
use kernel::{
    AppError, AppResult, Conversation, GatewayReportedUsage, GlobalConfig, MemoryStore,
    MessageRole, ModelStreamRequest, PermissionMode, ReasoningEffort, StreamAttemptOutput,
    TokenUsage,
};
use net::pi_gateway_proxy::PiGatewayProxy;
use serde_json::{json, Value};
use store::SqliteStore;
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinSet;

use super::bridge::PiTurnBridgeContext;
use super::config::{
    build_launch_spec, pi_provider_key, sync_managed_agent_dir, sync_managed_agent_profile,
    LaunchSpecParams, PiRuntimePaths, SyncedAgentProfile,
};
use super::runtime::PiRuntime;
use super::sequencer::PiRunSequencer;
use super::side_chat::format_active_plan_section;

pub(crate) fn resolve_active_workspace_path(conv: &Conversation) -> Option<PathBuf> {
    conv.worktree_path
        .as_deref()
        .or(conv.workspace_root.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn resolve_workspace_cwd(
    conv: &Conversation,
    paths: &PiRuntimePaths,
) -> (PathBuf, Option<PathBuf>) {
    let ws = resolve_active_workspace_path(conv);
    let cwd = ws
        .clone()
        .unwrap_or_else(|| paths.scratch_workspace_dir.clone());
    (cwd, ws)
}

pub(crate) fn active_leaf_id(
    store: &SqliteStore,
    conv: &Conversation,
) -> AppResult<Option<String>> {
    if conv.root_message_id.is_none() {
        return Ok(None);
    }
    Ok(store
        .get_active_path(&conv.id)?
        .last()
        .map(|n| n.id.clone()))
}

pub(crate) fn reported_to_token_usage(u: &GatewayReportedUsage) -> Option<TokenUsage> {
    u.prompt_tokens.map(|p| {
        let c = u.completion_tokens.unwrap_or(0);
        TokenUsage {
            prompt_tokens: Some(p),
            completion_tokens: Some(c),
            total_tokens: Some(u.total_tokens.unwrap_or(p.saturating_add(c))),
            cached_tokens: u.cached_tokens,
            reasoning_tokens: u.reasoning_tokens,
            cost_usd: None,
        }
    })
}

pub(crate) struct PiLaunchOpts<'a> {
    pub(crate) cfg: &'a GlobalConfig,
    pub(crate) proxy: &'a PiGatewayProxy,
    pub(crate) model_id: &'a str,
    pub(crate) thinking_level: &'static str,
    pub(crate) session: PiSessionTarget,
    pub(crate) mode: PermissionMode,
    pub(crate) cwd: PathBuf,
    pub(crate) workspace_root: Option<PathBuf>,
    pub(crate) append_system_prompts: Vec<String>,
    pub(crate) exclude_tools: Vec<String>,
    pub(crate) skills: Vec<PathBuf>,
    pub(crate) extra_read_only_paths: Vec<PathBuf>,
    pub(crate) allow_mcp: bool,
}

impl PiRuntime {
    pub(crate) fn build_pi_launch(
        &self,
        opts: PiLaunchOpts<'_>,
    ) -> AppResult<(SyncedAgentProfile, PiLaunchSpec)> {
        let (paths, store, url) = (self.paths(), self.store(), opts.proxy.base_url());
        let target = kernel::resolve_model_target(opts.cfg, opts.model_id);
        let provider = pi_provider_key(&target.provider_id);
        let joined = opts.append_system_prompts.join("\n\n");
        let profile = if joined.trim().is_empty() {
            sync_managed_agent_dir(paths, store, opts.cfg, &url, &[opts.model_id])?
        } else {
            sync_managed_agent_profile(
                paths,
                store,
                opts.cfg,
                &url,
                &[opts.model_id],
                Some(&joined),
            )?
        };
        let spec = build_launch_spec(LaunchSpecParams {
            paths,
            agent_dir_override: Some(profile.agent_dir.clone()),
            cwd: opts.cwd,
            workspace_root: opts.workspace_root,
            session: opts.session,
            mode: opts.mode,
            provider: &provider,
            model_id: &target.upstream_model_id,
            thinking_level: opts.thinking_level,
            tools: Vec::new(),
            exclude_tools: opts.exclude_tools,
            system_prompt: None,
            append_system_prompts: opts.append_system_prompts,
            skills: opts.skills,
            extra_read_only_paths: opts.extra_read_only_paths,
            enable_builtin_mcp: opts.allow_mcp && profile.has_enabled_mcp,
            proxy_port: Some(opts.proxy.port()),
            proxy_uds_path: opts.proxy.unix_socket_path().map(Path::to_path_buf),
        })?;
        Ok((profile, spec))
    }

    pub(crate) fn base_bridge_context(
        &self,
        sequencer: PiRunSequencer,
        grant: PiProxyTokenGrant,
        conversation_id: String,
        workspace_cwd: PathBuf,
        has_bound_workspace: bool,
        cancel_rx: watch::Receiver<bool>,
    ) -> PiTurnBridgeContext {
        let mut ctx = PiTurnBridgeContext::new(
            Arc::clone(&self.inner.store),
            Arc::clone(&self.inner.model_client_dyn),
            Arc::clone(&self.inner.browser),
            self.computer_driver(),
            Arc::clone(&self.inner.computer_control),
            Arc::clone(&self.inner.approvals),
            None,
            Arc::clone(&self.inner.memory),
            self.workspace_host(),
            None,
            sequencer,
            grant,
            conversation_id,
            workspace_cwd,
            has_bound_workspace,
            None,
            None,
            false,
            cancel_rx,
        );
        ctx.allowed_skill_roots = vec![self.paths().skills_dir.clone()];
        ctx
    }

    pub(crate) async fn collect_root_launch_prompts(
        &self,
        cfg: &GlobalConfig,
        conv: &Conversation,
    ) -> Vec<String> {
        let mut extras = Vec::new();
        if conv.permission_mode == PermissionMode::Plan {
            extras.push(
                "[PLAN MODE — 3-PHASE DECISION-COMPLETE PROTOCOL]\nYou are in read-only Plan mode. Inspect files and search context, never mutate files or run mutating commands, and produce a decision-complete plan with explicit verification steps.".to_string(),
            );
        }
        if !cfg.global_user_rules.trim().is_empty() {
            extras.push(cfg.global_user_rules.trim().to_string());
        }
        if let Some(prompt) = conv
            .skill_id
            .as_deref()
            .and_then(|sid| self.store().get_skill(sid).ok().flatten())
            .map(|sk| sk.system_prompt.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            extras.push(prompt);
        }
        if conv.context_end_message_id.is_none() {
            if let Some(plan_block) = self
                .store()
                .get_workflow_state(&conv.id)
                .ok()
                .and_then(|wf| format_active_plan_section(wf.as_ref()))
            {
                extras.push(plan_block);
            }
        }
        if let Ok(ssh_hosts) = self.inner.ssh.probe_profiles_cached().await {
            if !ssh_hosts.is_empty() {
                let mut block = String::from("## Configured SSH Hosts (`ssh_exec`)\n");
                for h in ssh_hosts {
                    let tag = if h.read_only_mode {
                        "read-only"
                    } else {
                        "read-write"
                    };
                    block.push_str(&format!(
                        "- profile_id=`{}` alias=`{}` label={:?} state={:?} ({tag})\n",
                        h.id, h.alias, h.label, h.state
                    ));
                }
                extras.push(block);
            }
        }
        extras
    }
}

pub(crate) async fn distill_single_user_turn(
    memory: &dyn MemoryStore,
    palace_id: &str,
    conversation_id: &str,
    message_id: &str,
    content: &str,
    tainted_by_untrusted: bool,
) -> AppResult<()> {
    let turns = [DistillableTurn {
        message_id: message_id.to_string(),
        role: MessageRole::User,
        content: content.to_string(),
        tainted_by_untrusted,
    }];
    auto_distill_pure_user_memories(palace_id, conversation_id, &turns, memory)
        .await
        .map(|_| ())
}

/// Binds one run/sub-run/group-bot/fanout-branch to its provider and allowed model IDs.
/// Includes canonical, requested, and unprefixed upstream IDs because `pi` profiles register
/// external provider models under their upstream ID while conversations store `<provider>/<id>`.
pub fn proxy_binding(config: &GlobalConfig, model_id: &str) -> (String, Vec<String>) {
    let target = kernel::resolve_model_target(config, model_id);
    let canonical = target.canonical_model_id();
    let mut allowed_models = Vec::with_capacity(3);
    for candidate in [
        model_id.to_string(),
        canonical,
        target.upstream_model_id.clone(),
    ] {
        if !candidate.is_empty() && !allowed_models.contains(&candidate) {
            allowed_models.push(candidate);
        }
    }
    (target.provider_id, allowed_models)
}

/// When the NOEXP key is absent but a provider-backed conversation model is active,
/// auxiliary work follows the current provider instead of falling back to factory Terra.
pub(crate) fn fallback_provider_model(
    store: &SqliteStore,
    config: &GlobalConfig,
    requested: &str,
) -> String {
    let requested = requested.trim();
    if !config.api_key.trim().is_empty() || requested.is_empty() {
        return requested.to_string();
    }
    if kernel::resolve_model_target(config, requested).provider_id != kernel::NOEXP_PROVIDER_ID {
        return requested.to_string();
    }
    let default_model = config.default_model.trim();
    if !default_model.is_empty()
        && kernel::resolve_model_target(config, default_model).provider_id
            != kernel::NOEXP_PROVIDER_ID
    {
        return default_model.to_string();
    }
    for provider in config.providers.iter().filter(|provider| provider.enabled) {
        if let Ok(models) = store.load_provider_catalog_cache(&provider.id) {
            if let Some(model) = models
                .into_iter()
                .find(|model| model.kind == kernel::ModelKind::Chat)
            {
                return model.id;
            }
        }
    }
    requested.to_string()
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn stream_aux_turn(
    runtime: &PiRuntime,
    cfg: &GlobalConfig,
    model: &str,
    reasoning_effort: ReasoningEffort,
    instructions: &str,
    user_texts: &[String],
    cancel_rx: &mut watch::Receiver<bool>,
    on_delta: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync),
) -> AppResult<StreamAttemptOutput> {
    let mut effective_cfg = cfg.clone();
    crate::pi::credentials::attach_provider_keys(runtime.store(), &mut effective_cfg)?;
    let model = fallback_provider_model(runtime.store(), &effective_cfg, model);
    let input: Vec<Value> = user_texts
        .iter()
        .map(|t| json!({ "role": "user", "content": [{ "type": "input_text", "text": t }] }))
        .collect();
    let req = ModelStreamRequest {
        directory_wait: Duration::ZERO,
        config: &effective_cfg,
        model: &model,
        instructions,
        input: input.as_slice().into(),
        tools: &[],
        reasoning_effort,
        on_accepted: None,
        on_notice: None,
        prompt_cache_key: None,
    };
    runtime
        .model_client()
        .stream_turn(req, cancel_rx, on_delta)
        .await
        .map_err(|f| f.error)
}

pub(crate) async fn run_bounded_indexed<I, T, Fut>(
    limit: usize,
    items: Vec<I>,
    make_fut: impl Fn(usize, I) -> Fut,
) -> Vec<(usize, AppResult<T>)>
where
    T: Send + 'static,
    Fut: Future<Output = AppResult<T>> + Send + 'static,
{
    assert!(limit > 0, "parallel worker limit must be positive");
    let gate = Arc::new(Semaphore::new(limit));
    let mut set = JoinSet::new();
    let mut indices = HashMap::with_capacity(items.len());
    for (idx, item) in items.into_iter().enumerate() {
        let (g, fut) = (Arc::clone(&gate), make_fut(idx, item));
        let task = set.spawn(async move {
            let _permit = g
                .acquire_owned()
                .await
                .map_err(|err| AppError::Internal(format!("Parallel worker gate closed: {err}")))?;
            fut.await
        });
        indices.insert(task.id(), idx);
    }
    let mut out = Vec::new();
    while let Some(joined) = set.join_next_with_id().await {
        let (id, result) = match joined {
            Ok((id, result)) => (id, result),
            Err(err) => {
                tracing::error!(error = %err, "Parallel worker terminated unexpectedly");
                (
                    err.id(),
                    Err(AppError::Internal(format!(
                        "Parallel worker terminated: {err}"
                    ))),
                )
            }
        };
        let index = indices
            .remove(&id)
            .expect("joined task has a registered input index");
        out.push((index, result));
    }
    out.sort_by_key(|(idx, _)| *idx);
    out
}

#[cfg(test)]
mod tests {
    use super::run_bounded_indexed;
    use super::*;

    #[test]
    fn group_and_fanout_models_bind_independent_provider_slots() {
        let mut config = GlobalConfig::default();
        config.providers = vec![
            kernel::ModelProviderConfig {
                id: "deepseek".into(),
                name: "DeepSeek".into(),
                base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
                api_kind: kernel::ProviderApiKind::OpenAiCompletions,
                enabled: true,
                api_key: String::new(),
                has_api_key: false,
            },
            kernel::ModelProviderConfig {
                id: "other".into(),
                name: "Other".into(),
                base_url: "https://api.other.example/v1".into(),
                api_kind: kernel::ProviderApiKind::OpenAiCompletions,
                enabled: true,
                api_key: String::new(),
                has_api_key: false,
            },
        ];
        let (noexp_provider, noexp_models) = proxy_binding(&config, kernel::DEFAULT_MODEL_ID);
        assert_eq!(noexp_provider, "noexp");
        assert_eq!(noexp_models, vec![kernel::DEFAULT_MODEL_ID.to_string()]);
        let (deepseek_provider, deepseek_models) = proxy_binding(&config, "deepseek/deepseek-chat");
        assert_eq!(deepseek_provider, "deepseek");
        assert_eq!(deepseek_models[0], "deepseek/deepseek-chat");
        let (other_provider, other_models) = proxy_binding(&config, "other/chat-pro");
        assert_eq!(other_provider, "other");
        assert_eq!(other_models[0], "other/chat-pro");
    }

    #[test]
    fn auxiliary_and_compaction_fall_back_to_the_active_provider_without_noexp_key() {
        let store = SqliteStore::open_in_memory().expect("store");
        let provider = kernel::ModelProviderConfig {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
            api_kind: kernel::ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: String::new(),
            has_api_key: false,
        };
        crate::pi::credentials::seed_provider_for_tests(&store, &provider).expect("provider");
        store
            .save_provider_catalog_cache(
                "deepseek",
                &[kernel::ModelSpec {
                    id: "deepseek/deepseek-chat".into(),
                    name: "deepseek-chat".into(),
                    provider: "DeepSeek".into(),
                    provider_id: "deepseek".into(),
                    context_window: Some(128_000),
                    kind: kernel::ModelKind::Chat,
                    is_estimated: false,
                    supported_efforts: Vec::new(),
                    default_effort: None,
                    unsupported_efforts: Vec::new(),
                }],
            )
            .expect("catalog");
        let mut config = GlobalConfig::default();
        config.providers = vec![provider];
        assert_eq!(
            fallback_provider_model(&store, &config, kernel::DEFAULT_MODEL_ID),
            "deepseek/deepseek-chat"
        );
        config.default_model = "deepseek/deepseek-chat".into();
        assert_eq!(
            ModelStreamRequest::auxiliary(&config, "system", "prompt").model,
            "deepseek/deepseek-chat"
        );
        config.api_key = "sk-noexp".into();
        assert_eq!(
            fallback_provider_model(&store, &config, kernel::DEFAULT_MODEL_ID),
            kernel::DEFAULT_MODEL_ID
        );
        assert_eq!(
            ModelStreamRequest::auxiliary(&config, "system", "prompt").model,
            kernel::DEFAULT_MODEL_ID
        );
    }

    #[test]
    fn bounded_workers_keep_a_result_for_a_panicking_worker() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let outcomes = run_bounded_indexed(2, vec![0, 1, 2], |_, item| async move {
                    assert_ne!(item, 1, "worker failure");
                    Ok(item)
                })
                .await;
                assert_eq!(outcomes.len(), 3, "worker failure must remain visible");
                assert_eq!(*outcomes[0].1.as_ref().unwrap(), 0);
                assert!(outcomes[1]
                    .1
                    .as_ref()
                    .unwrap_err()
                    .to_string()
                    .contains("worker failure"));
                assert_eq!(*outcomes[2].1.as_ref().unwrap(), 2);
                assert_eq!(
                    outcomes.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
                    vec![0, 1, 2]
                );
            });
    }
}
