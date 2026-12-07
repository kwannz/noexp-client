//! 职责：桌面（Tauri）与 HTTP 壳层共享的单一命令枚举（`Command`）与静态注册表（`COMMAND_ENTRIES`）。
//! 边界与依赖：归属 `crates/app`，由 `define_commands!` 一次声明并同时生成 `Command`、`ts-rs` 契约与执行入口。
//! 核心不变量/约束：每个命令唯一对应一个 wire tag；`desktop_only` 拒绝 HTTP 调用，`loopback_peer_only` 拒绝非环回连接（`ACC-040`）。

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

mod diagnostics;

use chrono::Utc;
use core::guard::hooks::{approve_workspace_hooks_for_dir, list_workspace_hooks_for_dir};
use core::guard::user_rules::{
    build_guard_rules_snapshot, delete_rule_exception_with_audit, delete_user_rule_with_audit,
    reset_guard_rules_with_audit, validate_and_save_rule_exception, validate_and_save_user_rule,
};
use core::orchestrate::roles::{list_all_agent_roles, validate_and_save_custom_role};
use core::prompt::text_gen::{
    generate_branch_name_via_gateway, generate_commit_message_via_gateway,
};
use core::tools::delegate::BuiltInRole;
use core::tools::list_permitted_computer_windows;
use kernel::*;
use serde::de::value::MapDeserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::dispatch_studio::{
    check_narration, check_transcription, check_video_encoder, encode_b64, log_video_err,
    render_narration,
};
use crate::scheduler::{compute_next_run_at, execute_schedule_job};
use crate::wiring::AppContext;

pub type CommandFuture<'a> = Pin<Box<dyn Future<Output = AppResult<Value>> + Send + 'a>>;
pub(crate) type CommandHandler =
    fn(&AppContext, Command, Arc<dyn EventSink>, CommandSource) -> CommandFuture<'_>;

pub(crate) struct CommandEntry {
    pub name: &'static str,
    pub handler: CommandHandler,
    available_over_http: bool,
    loopback_peer_only: bool,
    #[cfg(test)]
    result_binding: result_types::ResultBindingFn,
}

#[derive(Serialize)]
#[serde(transparent)]
pub struct UntypedJson(pub Value);

impl TS for UntypedJson {
    type WithoutGenerics = Self;
    fn name() -> String {
        "unknown".to_owned()
    }
    fn inline() -> String {
        Self::name()
    }
    fn inline_flattened() -> String {
        panic!("an untyped command result cannot be flattened into another type")
    }
    fn decl() -> String {
        "type UntypedJson = unknown;".to_owned()
    }
    fn decl_concrete() -> String {
        Self::decl()
    }
}

impl CommandEntry {
    const fn desktop_only(mut self) -> Self {
        self.available_over_http = false;
        self
    }
    const fn loopback_peer_only(mut self) -> Self {
        self.loopback_peer_only = true;
        self
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CommandSource {
    Native,
    Http { loopback_peer: bool },
}

impl CommandSource {
    pub(crate) fn require_loopback(self, name: &str) -> AppResult<()> {
        if matches!(
            self,
            Self::Http {
                loopback_peer: false
            }
        ) {
            return Err(AppError::coded(
                "ACC-040",
                ErrorClass::UserFixable,
                format!("'{name}' is only available on the computer running noexp"),
            ));
        }
        Ok(())
    }
}

fn command_variant_mismatch(expected: &str, actual: &str) -> AppError {
    AppError::bug(
        "APP-011",
        format!("Command dispatch table mismatch: expected '{expected}', received '{actual}'"),
        file!(),
        line!(),
    )
}

macro_rules! command_entry {
    (direct $name:literal, $pat:pat => |$ctx:ident $(, $sink:ident $(, $source:ident)?)?| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            loopback_peer_only: false,
            #[cfg(test)]
            result_binding: |dir| {
                result_types::result_binding_of(dir, |ctx_owned, cmd, _sink| async move {
                    let $ctx = &ctx_owned;
                    $(let $sink = _sink; $(let $source = CommandSource::Native;)?)?
                    match cmd {
                        $pat => AppResult::Ok($body),
                        other => Err(command_variant_mismatch(
                            $name,
                            command_name(&other).unwrap_or("<undeclared>"),
                        )),
                    }
                })
            },
            handler: |$ctx, cmd, _sink, _source| {
                Box::pin(async move {
                    $(let $sink = _sink; $(let $source = _source;)?)?
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err(command_variant_mismatch(
                            $name,
                            command_name(&other).unwrap_or("<undeclared>"),
                        )),
                    }
                })
            },
        }
    };
    (blocking $name:literal, $pat:pat => |$ctx:ident| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            loopback_peer_only: false,
            #[cfg(test)]
            result_binding: |dir| {
                result_types::result_binding_of(dir, |ctx_owned, cmd, _sink| async move {
                    let $ctx = &ctx_owned;
                    match cmd {
                        $pat => AppResult::Ok($body),
                        other => Err(command_variant_mismatch(
                            $name,
                            command_name(&other).unwrap_or("<undeclared>"),
                        )),
                    }
                })
            },
            handler: |$ctx, cmd, _sink, _source| {
                let ctx_owned = $ctx.clone();
                Box::pin(async move {
                    tokio::task::spawn_blocking(move || -> AppResult<Value> {
                        let $ctx = &ctx_owned;
                        match cmd {
                            $pat => Ok(serde_json::to_value($body)?),
                            other => Err(command_variant_mismatch(
                                $name,
                                command_name(&other).unwrap_or("<undeclared>"),
                            )),
                        }
                    })
                    .await
                    .map_err(|err| {
                        AppError::Internal(format!(
                            "Blocking SQLite task '{}' panicked or cancelled: {err}",
                            $name
                        ))
                    })?
                })
            },
        }
    };
}

macro_rules! define_commands {
    ($(
        $(#[$vattr:meta])*
        $kind:ident $name:literal, $variant:ident $( { $( $(#[$fattr:meta])* $fname:ident : $($fty:ident)::+ $(<$farg:ident>)? ),+ $(,)? } )?
            => |$ctx:ident $(, $sink:ident $(, $source:ident)?)?| $body:expr $(, $flag:ident)? ;
    )*) => {
        /// Unified command table shared identically by both `desktop` (Tauri) and `server` (HTTP) shells.
        #[derive(Debug, Clone, Serialize, Deserialize, TS)]
        #[serde(tag = "cmd", content = "args", rename_all = "snake_case")]
        #[serde(deny_unknown_fields)]
        pub enum Command {
            $(
                $(#[$vattr])*
                $variant $( { $( $(#[$fattr])* $fname : $($fty)::+ $(<$farg>)?, )+ } )?,
            )*
        }

        fn command_name(cmd: &Command) -> Option<&'static str> {
            match cmd {
                $(Command::$variant { .. } => Some($name),)*
            }
        }

        pub(crate) static COMMAND_ENTRIES: &[CommandEntry] = &[
            $(
                command_entry!(
                    $kind $name,
                    Command::$variant $( { $($fname),+ } )?
                        => |$ctx $(, $sink $(, $source)?)?| $body
                ) $(.$flag())?,
            )*
        ];
    };
}

define_commands! {
    direct "get_config", GetConfig => |ctx| ctx.get_config()?;
    #[serde(rename_all = "camelCase")] direct "save_config", SaveConfig { config: GlobalConfig } => |ctx| ctx.save_config(&config)?;
    direct "list_models", ListModels => |ctx| {
        let cfg = ctx.store.get_config()?;
        let ready = !cfg.api_key.trim().is_empty()
            || cfg.providers.iter().any(|provider| provider.enabled && provider.has_api_key);
        if !ready {
            Vec::new()
        } else {
            ctx.sync_gateway_models().await?
        }
    };
    direct "sync_gateway_models", SyncGatewayModels => |ctx| ctx.sync_gateway_models().await?;
    #[serde(rename_all = "camelCase")] direct "test_gateway_connection", TestGatewayConnection {
        config: GlobalConfig,
        #[serde(default)] #[ts(optional = nullable)] provider_id: Option<String>,
    } => |ctx| ctx.test_gateway_connection(&config, provider_id.as_deref()).await?;
    direct "list_skills", ListSkills => |ctx| ctx.list_skills()?;
    direct "list_system_skills", ListSystemSkills => |ctx| ctx.list_system_skills()?;
    #[serde(rename_all = "camelCase")] direct "get_system_skill_content", GetSystemSkillContent { skill_id: String } => |ctx| ctx.get_system_skill_content(&skill_id)?;
    #[serde(rename_all = "camelCase")] direct "update_system_skill_state", UpdateSystemSkillState { op: SystemSkillPrefOp } => |ctx| ctx.update_system_skill_state(op)?;
    #[serde(rename_all = "camelCase")] blocking "list_conversations", ListConversations { query: Option<String> } => |ctx| ctx.list_conversations(query.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "create_conversation", CreateConversation {
        title: Option<String>,
        active_model: Option<String>,
        skill_id: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] workspace_root: Option<String>,
    } => |ctx| match workspace_root.as_deref() {
        Some(folder) => ctx.create_conversation_in_workspace(title, active_model, skill_id, folder)?,
        None => ctx.create_conversation(title, active_model, skill_id)?,
    };
    #[serde(rename_all = "camelCase")] direct "rename_conversation", RenameConversation { conversation_id: String, title: String } => |ctx| ctx.store.rename_conversation(&conversation_id, &title)?;
    #[serde(rename_all = "camelCase")] direct "update_conversation_model", UpdateConversationModel { conversation_id: String, model: String } => |ctx| ctx.store.update_conversation_model(&conversation_id, &model)?;
    #[serde(rename_all = "camelCase")] direct "update_conversation_skill", UpdateConversationSkill { conversation_id: String, skill_id: Option<String> } => |ctx| ctx.store.update_conversation_skill(&conversation_id, skill_id.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "compact_conversation", CompactConversation {
        conversation_id: String,
        /// `/compact [instructions]`: extra focus for the summary (pi `customInstructions`).
        #[serde(default)] #[ts(optional = nullable)] instructions: Option<String>,
    } => |ctx, sink| ctx.pi.compact_conversation(&conversation_id, instructions.as_deref(), Some(ctx.build_ssh_bridge_callback()), sink).await?;
    #[serde(rename_all = "camelCase")] direct "cancel_compaction", CancelCompaction { conversation_id: String } => |ctx| ctx.pi.cancel_compaction(&conversation_id);
    #[serde(rename_all = "camelCase")] direct "delete_conversation", DeleteConversation { conversation_id: String } => |ctx| ctx.delete_conversation(&conversation_id).await?;
    #[serde(rename_all = "camelCase")] direct "delete_message_node", DeleteMessageNode { conversation_id: String, message_id: String } => |ctx| ctx.delete_message_node(&conversation_id, &message_id)?;
    #[serde(rename_all = "camelCase")] blocking "get_conversation_tree", GetConversationTree { conversation_id: String } => |ctx| ctx.get_conversation_tree(&conversation_id)?;
    #[serde(rename_all = "camelCase")] blocking "save_conversation_draft", SaveConversationDraft { conversation_id: String, text: String, expected_revision: u32 } => |ctx| ctx.store.save_conversation_draft(&conversation_id, &text, expected_revision)?;
    #[serde(rename_all = "camelCase")] blocking "switch_branch", SwitchBranch { conversation_id: String, parent_id: String, child_id: String } => |ctx| ctx.switch_branch(&conversation_id, &parent_id, &child_id)?;
    #[serde(rename_all = "camelCase")] blocking "fork_conversation", ForkConversation {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] from_message_id: Option<String>,
    } => |ctx| ctx.fork_conversation(&conversation_id, from_message_id.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "set_message_muted", SetMessageMuted { conversation_id: String, message_id: String, muted: bool } => |ctx| ctx.store.set_message_muted_and_budget(&conversation_id, &message_id, muted)?;
    #[serde(rename_all = "camelCase")] blocking "get_token_budget", GetTokenBudget { conversation_id: String } => |ctx| ctx.get_token_budget(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "list_compaction_segments", ListCompactionSegments { conversation_id: String } => |ctx| ctx.list_compaction_segments(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "restore_compacted_segment", RestoreCompactedSegment { conversation_id: String, segment_id: String } => |ctx| {
        let _restored = ctx.store.set_compaction_segment_restored(&conversation_id, &segment_id, true)?;
        ctx.store.get_tree_view(&conversation_id)?
    };
    #[serde(rename_all = "camelCase")] direct "fetch_stored_output", FetchStoredOutput {
        ref_id: String,
        #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>,
    } => |ctx| match conversation_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(cid) => ctx.store.get_stored_output_for_conversation(cid, &ref_id)?,
        None => ctx.store.get_stored_output(&ref_id)?,
    };
    #[serde(rename_all = "camelCase")] direct "enhance_prompt", EnhancePrompt { raw_prompt: String, skill_id: Option<String>, model_id: Option<String> } => |ctx| ctx.enhance_prompt(&raw_prompt, skill_id.as_deref(), model_id.as_deref()).await?;
    #[serde(rename_all = "camelCase")] direct "send_message", SendMessage { req: SendMessageRequest } => |ctx, sink| ctx.send_message(req, sink)?;
    #[serde(rename_all = "camelCase")] direct "retry_message_with_model", RetryMessageWithModel { req: RetryMessageRequest } => |ctx, sink| ctx.retry_message_tracked(req, sink)?;
    #[serde(rename_all = "camelCase")] direct "cancel_run", CancelRun { run_id: String } => |ctx| ctx.cancel_run(&run_id);
    #[serde(rename_all = "camelCase")] blocking "list_group_bots", ListGroupBots { conversation_id: String } => |ctx| ctx.store.list_group_bots(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "save_group_bots", SaveGroupBots { conversation_id: String, bots: Vec<GroupBot> } => |ctx| ctx.save_group_bots(&conversation_id, bots).await?;
    #[serde(rename_all = "camelCase")] direct "send_group_message", SendGroupMessage { req: GroupMessageRequest } => |ctx, sink| ctx.pi.send_group_message(req, sink)?;
    #[serde(rename_all = "camelCase")] direct "cancel_group_round", CancelGroupRound { round_id: String } => |ctx| ctx.pi.cancel_group_round(&round_id);
    direct "list_browser_spaces", ListBrowserSpaces => |ctx| ctx.browser.list_spaces().await?;
    #[serde(rename_all = "camelCase")] direct "allocate_browser_space", AllocateBrowserSpace {
        conversation_id: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] profile_id: Option<String>,
    } => |ctx, sink| ctx.allocate_browser_space_with_profile(conversation_id, profile_id, sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "release_browser_space", ReleaseBrowserSpace { space_id: String } => |ctx| ctx.release_browser_space(&space_id).await?;
    #[serde(rename_all = "camelCase")] direct "pick_browser_element", PickBrowserElement { space_id: String } => |ctx| UntypedJson(ctx.browser.pick_element(&space_id).await?);
    #[serde(rename_all = "camelCase")] direct "execute_browser_script", ExecuteBrowserScript { req: BrowserExecRequest } => |ctx, sink| ctx.execute_browser_script(req, sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "resolve_ask", ResolveAsk {
        request_id: String,
        approved: bool,
        note: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] decision: Option<AskDecision>,
    } => |ctx, sink, source| {
        if request_id.starts_with("pty:") { source.require_loopback("Interactive terminal approval")?; }
        ctx.resolve_ask_with_decision(&request_id, approved, note, decision, sink.as_ref())?
    };
    direct "list_pending_asks", ListPendingAsks => |ctx| ctx.list_pending_asks();
    direct "list_ssh_config_aliases", ListSshConfigAliases => |ctx| ctx.ssh.list_config_aliases()?;
    direct "list_ssh_profiles", ListSshProfiles => |ctx| ctx.ssh.list_profiles().await?;
    #[serde(rename_all = "camelCase")] direct "save_ssh_profile", SaveSshProfile { profile: SshHostConfig } => |ctx, sink| ctx.save_ssh_profile(&profile, sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "delete_ssh_profile", DeleteSshProfile { profile_id: String } => |ctx| ctx.delete_ssh_profile(&profile_id).await?;
    #[serde(rename_all = "camelCase")] direct "connect_ssh_profile", ConnectSshProfile { profile_id: String, read_only_mode: Option<bool> } => |ctx, sink| ctx.connect_ssh_profile(&profile_id, read_only_mode.unwrap_or(true), sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "disconnect_ssh_profile", DisconnectSshProfile { profile_id: String } => |ctx, sink| ctx.disconnect_ssh_profile(&profile_id, sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "add_ssh_port_forward", AddSshPortForward { profile_id: String, local_port: u16, remote_port: u16 } => |ctx, sink| AppContext::emit_ssh_summary(ctx.ssh.add_port_forward(&profile_id, local_port, remote_port).await, sink.as_ref())?;
    #[serde(rename_all = "camelCase")] direct "cancel_ssh_port_forward", CancelSshPortForward { profile_id: String, local_port: u16, remote_port: u16 } => |ctx, sink| AppContext::emit_ssh_summary(ctx.ssh.cancel_port_forward(&profile_id, local_port, remote_port).await, sink.as_ref())?;
    #[serde(rename_all = "camelCase")] direct "execute_ssh_command", ExecuteSshCommand { req: SshExecRequest } => |ctx, sink| ctx.execute_ssh_command(req, sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "bind_conversation_ssh", BindConversationSsh { conversation_id: String, profile_id: Option<String> } => |ctx| ctx.bind_conversation_ssh(&conversation_id, profile_id.as_deref()).await?;
    #[serde(rename_all = "camelCase")] direct "set_ssh_remote_dir", SetSshRemoteDir { profile_id: String, remote_dir: Option<String> } => |ctx, sink| AppContext::emit_ssh_summary(ctx.ssh.set_remote_dir(&profile_id, remote_dir.as_deref()).await, sink.as_ref())?;
    #[serde(rename_all = "camelCase")] direct "list_ssh_remote_dir", ListSshRemoteDir { profile_id: String, path: Option<String> } => |ctx| ctx.ssh.list_remote_dir(&profile_id, path.as_deref()).await?;
    #[serde(rename_all = "camelCase")] direct "read_ssh_remote_file", ReadSshRemoteFile { profile_id: String, path: String } => |ctx| ctx.ssh.read_remote_file(&profile_id, &path).await?;
    #[serde(rename_all = "camelCase")] direct "get_run_trace", GetRunTrace { run_id: Option<String>, conversation_id: Option<String>, limit: Option<u32> } => |ctx| ctx.get_run_trace(run_id.as_deref(), conversation_id.as_deref(), limit)?;
    #[serde(rename_all = "camelCase")] direct "report_client_log", ReportClientLog { entry: ClientLogEntry } => |ctx| {
        let _ctx = ctx;
        AppContext::report_client_log(&entry)
    };
    direct "list_palaces", ListPalaces => |ctx| ctx.list_palaces()?;
    #[serde(rename_all = "camelCase")] direct "save_palace", SavePalace { palace: PalaceConfig } => |ctx| ctx.save_palace(&palace)?;
    #[serde(rename_all = "camelCase")] direct "delete_palace", DeletePalace { palace_id: String } => |ctx| ctx.delete_palace(&palace_id)?;
    #[serde(rename_all = "camelCase")] direct "mount_palaces", MountPalaces { conversation_id: String, palace_ids: Vec<String> } => |ctx| ctx.mount_palaces(&conversation_id, &palace_ids)?;
    #[serde(rename_all = "camelCase")] direct "list_mounted_palaces", ListMountedPalaces { conversation_id: String } => |ctx| ctx.store.list_conversation_palaces(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "list_memories", ListMemories { palace_id: String, room: Option<String>, query: Option<String>, limit: Option<u32> } => |ctx| ctx.list_memories(&palace_id, room.as_deref(), query.as_deref(), limit).await?;
    #[serde(rename_all = "camelCase")] direct "remember_entry", RememberEntry {
        palace_id: String,
        room: String,
        content: String,
        conversation_id: Option<String>,
        message_id: Option<String>,
        #[serde(default)] source: MemorySource,
    } => |ctx, sink| ctx.memory.remember_entry(&palace_id, &room, &content, conversation_id, message_id, source, sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "delete_memory", DeleteMemory { palace_id: String, entry_id: String } => |ctx| ctx.memory.delete(&palace_id, &entry_id).await?;
    #[serde(rename_all = "camelCase")] direct "export_palace", ExportPalace { palace_id: String } => |ctx| ctx.memory.export_entries(&palace_id).await?;
    #[serde(rename_all = "camelCase")] direct "import_palace", ImportPalace { palace_id: String, entries: Vec<MemoryEntry> } => |ctx| ctx.memory.import_palace(&palace_id, &entries).await?;
    #[serde(rename_all = "camelCase")] direct "rebuild_palace_index", RebuildPalaceIndex { palace_id: String } => |ctx| ctx.memory.rebuild_palace_index(&palace_id).await?;
    direct "list_browser_profiles", ListBrowserProfiles => |ctx| ctx.browser.list_profiles().await?;
    #[serde(rename_all = "camelCase")] direct "cancel_browser_exec", CancelBrowserExec { space_id: String } => |ctx| ctx.browser.cancel_active(&space_id).await?;
    #[serde(rename_all = "camelCase")] direct "list_site_permissions", ListSitePermissions { conversation_id: String } => |ctx| ctx.store.list_site_permissions(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "revoke_site_permission", RevokeSitePermission { conversation_id: String, origin: String } => |ctx| ctx.store.revoke_site_permission(&conversation_id, &origin)?;
    #[serde(rename_all = "camelCase")] direct "list_conversation_capabilities", ListConversationCapabilities { conversation_id: String } => |ctx| ctx.list_conversation_capabilities(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "revoke_conversation_capability", RevokeConversationCapability { conversation_id: String, capability: CapabilityKind } => |ctx| ctx.revoke_conversation_capability(&conversation_id, capability)?;
    direct "list_plugins", ListPlugins => |ctx| ctx.list_plugins()?;
    #[serde(rename_all = "camelCase")] direct "register_plugin_manifest", RegisterPluginManifest { manifest: PluginManifest } => |ctx| ctx.register_plugin_manifest(manifest)?;
    #[serde(rename_all = "camelCase")] direct "approve_plugin_start", ApprovePluginStart { plugin_id: String } => |ctx| ctx.approve_plugin_start(&plugin_id).await?;
    #[serde(rename_all = "camelCase")] direct "enable_plugin_tools", EnablePluginTools { plugin_id: String } => |ctx| ctx.enable_plugin_tools(&plugin_id)?;
    #[serde(rename_all = "camelCase")] direct "disable_plugin", DisablePlugin { plugin_id: String } => |ctx| ctx.disable_plugin(&plugin_id).await?;
    #[serde(rename_all = "camelCase")] direct "delete_plugin", DeletePlugin { plugin_id: String } => |ctx| {
        let deleted = ctx.store.delete_plugin(&plugin_id)?;
        if deleted { ctx.pi.evict_idle_processes(); }
        deleted
    };
    #[serde(rename_all = "camelCase")] direct "set_plugin_tool_auto_approve", SetPluginToolAutoApprove { plugin_id: String, tool_name: String, auto_approve: bool } => |ctx| ctx.set_plugin_tool_auto_approve(&plugin_id, &tool_name, auto_approve)?;
    direct "list_guard_rules", ListGuardRules => |ctx| build_guard_rules_snapshot(ctx.store.as_ref())?;
    #[serde(rename_all = "camelCase")] direct "save_user_guard_rule", SaveUserGuardRule { rule: UserGuardRule } => |ctx| validate_and_save_user_rule(ctx.store.as_ref(), &rule)?;
    #[serde(rename_all = "camelCase")] direct "delete_user_guard_rule", DeleteUserGuardRule { rule_id: String } => |ctx| delete_user_rule_with_audit(ctx.store.as_ref(), &rule_id)?;
    #[serde(rename_all = "camelCase")] direct "save_rule_exception", SaveRuleException { exception: GuardRuleException } => |ctx| validate_and_save_rule_exception(ctx.store.as_ref(), &exception)?;
    #[serde(rename_all = "camelCase")] direct "delete_rule_exception", DeleteRuleException { exception_id: String } => |ctx| delete_rule_exception_with_audit(ctx.store.as_ref(), &exception_id)?;
    direct "reset_guard_rules", ResetGuardRules => |ctx| reset_guard_rules_with_audit(ctx.store.as_ref())?;
    direct "list_agent_roles", ListAgentRoles => |ctx| list_all_agent_roles(ctx.store.as_ref())?;
    #[serde(rename_all = "camelCase")] direct "save_custom_role", SaveCustomRole { role: CustomRoleConfig } => |ctx| validate_and_save_custom_role(ctx.store.as_ref(), &role)?;
    #[serde(rename_all = "camelCase")] direct "delete_custom_role", DeleteCustomRole { role_id: String } => |ctx| {
        if BuiltInRole::from_str_name(&role_id).is_some() {
            return Err(AppError::InvalidInput(format!("Built-in role '{role_id}' cannot be deleted")));
        }
        ctx.store.delete_custom_role(&role_id)?
    };
    direct "run_diagnose", RunDiagnose => |ctx| ctx.run_diagnose().await?;
    direct "list_startup_cleanup_failures", ListStartupCleanupFailures => |ctx| ctx.list_startup_cleanup_failures();
    #[serde(rename_all = "camelCase")] direct "submit_feedback", SubmitFeedback {
        title: String,
        description: String,
        #[serde(default)] #[ts(optional = nullable)] error_code: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] source_file: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] source_line: Option<u32>,
        #[serde(default)] #[ts(optional = nullable)] module_path: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] run_id: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>,
        #[serde(default)] tags: Vec<String>,
        #[serde(default)] #[ts(optional = nullable)] contact_email: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] upload_to_gateway: Option<bool>,
    } => |ctx| ctx.submit_feedback(title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags, contact_email, upload_to_gateway).await?;
    #[serde(rename_all = "camelCase")] direct "retry_feedback_upload", RetryFeedbackUpload {
        feedback_id: String,
        #[serde(default)] #[ts(optional = nullable)] contact_email: Option<String>,
    } => |ctx| ctx.retry_feedback_upload(&feedback_id, contact_email).await?;
    #[serde(rename_all = "camelCase")] direct "list_feedback", ListFeedback {
        #[serde(default)] #[ts(optional = nullable)] status: Option<FeedbackStatus>,
        #[serde(default)] #[ts(optional = nullable)] tag: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] limit: Option<u32>,
    } => |ctx| ctx.list_feedback(status, tag.as_deref(), limit)?;
    #[serde(rename_all = "camelCase")] direct "update_feedback_status", UpdateFeedbackStatus { feedback_id: String, status: FeedbackStatus } => |ctx| ctx.update_feedback_status(&feedback_id, status)?;
    #[serde(rename_all = "camelCase")] direct "delete_feedback_report", DeleteFeedbackReport { id: String } => |ctx| ctx.delete_feedback_report(&id)?;
    #[serde(rename_all = "camelCase")] direct "get_monitor_dashboard", GetMonitorDashboard {
        #[serde(default)] #[ts(optional = nullable)] window_hours: Option<u32>,
    } => |ctx| ctx.get_monitor_dashboard(window_hours)?;
    direct "list_version_milestones", ListVersionMilestones => |ctx| ctx.list_version_milestones()?;
    #[serde(rename_all = "camelCase")] direct "save_skill", SaveSkill { skill: Skill } => |ctx| {
        let saved = ctx.store.save_skill(&skill)?;
        ctx.pi.evict_idle_processes();
        saved
    };
    #[serde(rename_all = "camelCase")] direct "delete_skill", DeleteSkill { skill_id: String } => |ctx| {
        let deleted = ctx.store.delete_skill(&skill_id)?;
        ctx.pi.evict_idle_processes();
        deleted
    };
    direct "export_skills", ExportSkills => |ctx| ctx.list_skills()?;
    #[serde(rename_all = "camelCase")] direct "import_skills", ImportSkills { skills: Vec<Skill> } => |ctx| {
        let imported = skills.into_iter().map(|p| ctx.store.save_skill(&p)).collect::<AppResult<Vec<_>>>()?;
        ctx.pi.evict_idle_processes();
        imported
    };
    #[serde(rename_all = "camelCase")] direct "update_conversation_tags", UpdateConversationTags { conversation_id: String, tags: Vec<String> } => |ctx| ctx.store.update_conversation_tags(&conversation_id, &tags)?;
    direct "list_schedule_jobs", ListScheduleJobs => |ctx| ctx.store.list_schedule_jobs()?;
    #[serde(rename_all = "camelCase")] direct "save_schedule_job", SaveScheduleJob { job: ScheduleJob } => |ctx| ctx.save_schedule_job(job)?;
    #[serde(rename_all = "camelCase")] direct "list_schedule_versions", ListScheduleVersions { job_id: String } => |ctx| ctx.store.list_schedule_versions(&job_id)?;
    #[serde(rename_all = "camelCase")] direct "restore_schedule_version", RestoreScheduleVersion { job_id: String, revision: u32, expected_revision: u32 } => |ctx| {
        ctx.store
            .restore_schedule_version(&job_id, revision, expected_revision, |trigger| compute_next_run_at(trigger, Utc::now()))
            .inspect_err(|err| tracing::warn!(code = err.code(), job_id = %job_id, revision, error = %err, "restore_schedule_version_failed"))?
    };
    #[serde(rename_all = "camelCase")] direct "delete_schedule_job", DeleteScheduleJob { job_id: String } => |ctx| ctx.store.delete_schedule_job(&job_id)?;
    #[serde(rename_all = "camelCase")] direct "toggle_schedule_job", ToggleScheduleJob { job_id: String, enabled: bool } => |ctx| {
        let mut job = ctx.store.get_schedule_job(&job_id)?;
        job.enabled = enabled;
        job.next_run_at = if enabled { compute_next_run_at(&job.trigger, Utc::now())? } else { None };
        ctx.store.save_schedule_job(&job)?
    };
    #[serde(rename_all = "camelCase")] direct "run_schedule_job_now", RunScheduleJobNow {
        job_id: String,
        /// One-time text appended to this run's message only (CREAO-10); the job is unchanged.
        #[serde(default)] #[ts(optional = nullable)] input: Option<String>,
    } => |ctx| execute_schedule_job(ctx, &job_id, "manual", input.as_deref()).await?;
    #[serde(rename_all = "camelCase")] direct "list_schedule_runs", ListScheduleRuns {
        #[serde(default)] #[ts(optional = nullable)] job_id: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] limit: Option<u32>,
    } => |ctx| ctx.store.list_schedule_runs(job_id.as_deref(), limit.unwrap_or(50) as usize)?;
    #[serde(rename_all = "camelCase")] direct "list_todos", ListTodos {
        #[serde(default)] #[ts(optional = nullable)] include_done: Option<bool>,
        #[serde(default)] #[ts(optional = nullable)] tag: Option<String>,
    } => |ctx| ctx.list_todos(include_done.unwrap_or(true), tag.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "save_todo", SaveTodo { todo: TodoItem } => |ctx| ctx.save_todo(todo)?;
    #[serde(rename_all = "camelCase")] direct "delete_todo", DeleteTodo { todo_id: String } => |ctx| ctx.delete_todo(&todo_id)?;
    #[serde(rename_all = "camelCase")] direct "list_work_tasks", ListWorkTasks {
        #[serde(default)] #[ts(optional = nullable)] status: Option<WorkTaskStatus>,
        #[serde(default)] #[ts(optional = nullable)] assigned_role: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] tag: Option<String>,
    } => |ctx| ctx.list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "save_work_task", SaveWorkTask { task: WorkTaskItem } => |ctx| ctx.save_work_task(task)?;
    #[serde(rename_all = "camelCase")] direct "delete_work_task", DeleteWorkTask { task_id: String } => |ctx| ctx.delete_work_task(&task_id)?;
    #[serde(rename_all = "camelCase")] direct "bind_workspace", BindWorkspace {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] workspace_root: Option<String>,
    } => |ctx| ctx.bind_workspace(&conversation_id, workspace_root.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "create_workspace", CreateWorkspace {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] name: Option<String>,
    } => |ctx, sink| ctx.create_workspace(&conversation_id, name.as_deref(), sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "reveal_workspace", RevealWorkspace { conversation_id: String } => |ctx| ctx.reveal_workspace(&conversation_id).await?, desktop_only;
    #[serde(rename_all = "camelCase")] direct "get_workspace_status", GetWorkspaceStatus { conversation_id: String } => |ctx| ctx.get_workspace_status(&conversation_id).await?;
    #[serde(rename_all = "camelCase")] direct "create_git_worktree", CreateGitWorktree { conversation_id: String, branch_name: String } => |ctx| ctx.create_git_worktree(&conversation_id, &branch_name).await?;
    #[serde(rename_all = "camelCase")] direct "get_git_diff", GetGitDiff { conversation_id: String } => |ctx| {
        let dir = AppContext::active_workspace_dir(&ctx.store.get_conversation(&conversation_id)?)?;
        match &ctx.workspace_host { Some(h) => h.git_diff(&dir).await?, None => String::new() }
    };
    #[serde(rename_all = "camelCase")] direct "get_structured_diff", GetStructuredDiff {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] scope: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] checkpoint_id: Option<String>,
    } => |ctx| ctx.get_structured_diff(&conversation_id, scope.as_deref(), checkpoint_id.as_deref()).await?;
    #[serde(rename_all = "camelCase")] direct "create_checkpoint", CreateCheckpoint { conversation_id: String, label: String } => |ctx| ctx.create_checkpoint(&conversation_id, &label).await?;
    #[serde(rename_all = "camelCase")] direct "review_hunk", ReviewHunk { conversation_id: String, scope: String, checkpoint_id: Option<String>, file_path: String, hunk: DiffHunk, decision: HunkDecision } => |ctx| ctx.review_hunk(&conversation_id, &scope, checkpoint_id.as_deref(), &file_path, &hunk, decision).await?;
    #[serde(rename_all = "camelCase")] direct "undo_turn", UndoTurn { conversation_id: String } => |ctx| ctx.undo_turn(&conversation_id).await?;
    #[serde(rename_all = "camelCase")] direct "redo_turn", RedoTurn { conversation_id: String } => |ctx| ctx.redo_turn(&conversation_id).await?;
    #[serde(rename_all = "camelCase")] direct "rollback_checkpoint", RollbackCheckpoint {
        conversation_id: String,
        checkpoint_id: String,
        #[serde(default)] #[ts(optional = nullable)] truncate_conversation: Option<bool>,
    } => |ctx| ctx.rollback_checkpoint_with_options(&conversation_id, &checkpoint_id, truncate_conversation == Some(true)).await?;
    #[serde(rename_all = "camelCase")] direct "revert_checkpoint_file", RevertCheckpointFile { conversation_id: String, checkpoint_id: String, file_path: String } => |ctx| ctx.revert_checkpoint_file(&conversation_id, &checkpoint_id, &file_path).await?;
    #[serde(rename_all = "camelCase")] direct "set_conversation_permission", SetConversationPermission { conversation_id: String, mode: PermissionMode } => |ctx| ctx.set_conversation_permission(&conversation_id, mode).await?;
    #[serde(rename_all = "camelCase")] direct "execute_terminal_command", ExecuteTerminalCommand { req: TerminalExecRequest } => |ctx, sink| ctx.execute_terminal_command(req, sink).await?;
    #[serde(rename_all = "camelCase")] direct "execute_interactive_terminal", ExecuteInteractiveTerminal { req: TerminalExecRequest, size: TerminalSize } => |ctx, sink| ctx.execute_interactive_terminal(req, size, sink).await?, loopback_peer_only;
    direct "list_terminal_sessions", ListTerminalSessions => |ctx| ctx.require_workspace_host()?.terminal_sessions(), loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "write_terminal", WriteTerminal { exec_id: String, input: String } => |ctx| ctx.require_workspace_host()?.write_terminal(&exec_id, &input).await?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "resize_terminal", ResizeTerminal { exec_id: String, size: TerminalSize } => |ctx| ctx.require_workspace_host()?.resize_terminal(&exec_id, size.validate()?)?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "detach_terminal", DetachTerminal { exec_id: String } => |ctx, sink| ctx.detach_terminal(&exec_id, sink).await?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "signal_terminal", SignalTerminal { exec_id: String, signal: TerminalSignal } => |ctx| ctx.require_workspace_host()?.signal_terminal(&exec_id, signal)?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "cancel_terminal_command", CancelTerminalCommand { exec_id: String } => |ctx, _sink, source| {
        ctx.guard_terminal_peer(&exec_id, source)?;
        ctx.cancel_terminal_command(&exec_id).await?
    };
    #[serde(rename_all = "camelCase")] direct "get_workflow_state", GetWorkflowState { conversation_id: String } => |ctx| ctx.get_workflow_state(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "save_workflow_plan", SaveWorkflowPlan { state: WorkflowState } => |ctx| ctx.save_workflow_plan(state)?;
    #[serde(rename_all = "camelCase")] direct "approve_workflow_plan", ApproveWorkflowPlan {
        conversation_id: String,
        /// CREAO-12: the revision (`updatedAt`) the user reviewed; a changed plan is refused.
        #[serde(default)] expected_updated_at: Option<String>,
    } => |ctx| ctx.approve_workflow_plan(&conversation_id, expected_updated_at.as_deref()).await?;
    #[serde(rename_all = "camelCase")] direct "run_approved_workflow", RunApprovedWorkflow { conversation_id: String, expected_updated_at: String } => |ctx, sink| ctx.run_approved_workflow(&conversation_id, &expected_updated_at, sink)?;
    #[serde(rename_all = "camelCase")] direct "advance_workflow_stage", AdvanceWorkflowStage { conversation_id: String, stage: WorkflowStage } => |ctx, sink| ctx.advance_workflow_stage_async(&conversation_id, stage, sink).await?;
    direct "list_background_tasks", ListBackgroundTasks => |ctx| ctx.list_background_tasks()?;
    #[serde(rename_all = "camelCase")] direct "cancel_background_task", CancelBackgroundTask { task_id: String } => |ctx, _sink, source| {
        if let Some(exec_id) = task_id.strip_prefix("term:") { ctx.guard_terminal_peer(exec_id, source)?; }
        ctx.cancel_background_task(&task_id).await?
    };
    #[serde(rename_all = "camelCase")] direct "list_workspace_hooks", ListWorkspaceHooks { conversation_id: String } => |ctx| {
        let dir = AppContext::active_workspace_dir(&ctx.store.get_conversation(&conversation_id)?)?;
        list_workspace_hooks_for_dir(ctx.store.as_ref(), Path::new(&dir), Some(ctx.data_dir.as_path()))?
    };
    #[serde(rename_all = "camelCase")] direct "approve_workspace_hooks", ApproveWorkspaceHooks { conversation_id: String, config_sha256: String } => |ctx| {
        let dir = AppContext::active_workspace_dir(&ctx.store.get_conversation(&conversation_id)?)?;
        approve_workspace_hooks_for_dir(ctx.store.as_ref(), Path::new(&dir), Some(ctx.data_dir.as_path()), &config_sha256)?
    };
    #[serde(rename_all = "camelCase")] direct "generate_commit_message", GenerateCommitMessage {
        conversation_id: String,
        #[serde(default)] files: Vec<String>,
    } => |ctx| {
        let conv = ctx.store.get_conversation(&conversation_id)?;
        let dir = AppContext::active_workspace_dir(&conv)?;
        let mut cfg = ctx.store.get_config()?;
        crate::pi::credentials::attach_provider_keys(&ctx.store, &mut cfg)?;
        cfg.default_model =
            crate::pi::fallback_provider_model(&ctx.store, &cfg, &conv.active_model);
        let (stat, patch) = drivers::workspace_git::git_diff_stat_and_patch_for_files(&dir, &files).await?;
        generate_commit_message_via_gateway(ctx.model_client.as_ref(), &cfg, &stat, &patch, None).await?
    };
    #[serde(rename_all = "camelCase")] direct "generate_branch_name", GenerateBranchName {
        #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>,
        user_message: String,
        #[serde(default)] #[ts(optional = nullable)] naming_mode: Option<String>,
    } => |ctx| {
        let mut cfg = ctx.store.get_config()?;
        crate::pi::credentials::attach_provider_keys(&ctx.store, &mut cfg)?;
        let requested = match conversation_id {
            Some(conversation_id) => ctx.store.get_conversation(&conversation_id)?.active_model,
            None => cfg.default_model.clone(),
        };
        cfg.default_model = crate::pi::fallback_provider_model(&ctx.store, &cfg, &requested);
        let cand = generate_branch_name_via_gateway(ctx.model_client.as_ref(), &cfg, &user_message, naming_mode.as_deref()).await?;
        drivers::workspace_git::validate_git_branch_name(&cand)?
    };
    #[serde(rename_all = "camelCase")] direct "commit_workspace_changes", CommitWorkspaceChanges {
        conversation_id: String,
        subject: String,
        #[serde(default)] body: String,
        files: Vec<String>,
    } => |ctx, sink| ctx.commit_workspace_changes(&conversation_id, &subject, &body, &files, sink).await?;
    #[serde(rename_all = "camelCase")] direct "push_workspace_branch", PushWorkspaceBranch {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] remote: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] branch: Option<String>,
    } => |ctx, sink| ctx.push_workspace_branch(&conversation_id, remote.as_deref(), branch.as_deref(), sink).await?;
    #[serde(rename_all = "camelCase")] direct "start_prompt_fanout", StartPromptFanout { conversation_id: String, prompt: String, targets: Vec<String> } => |ctx, sink| ctx.start_prompt_fanout(&conversation_id, &prompt, &targets, sink).await?;
    #[serde(rename_all = "camelCase")] direct "get_fanout_session", GetFanoutSession {
        #[serde(default)] #[ts(optional = nullable)] session_id: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>,
    } => |ctx| ctx.get_fanout_session(session_id.as_deref(), conversation_id.as_deref())?;
    #[serde(rename_all = "camelCase")] direct "merge_fanout_branch", MergeFanoutBranch { session_id: String, branch_id: String } => |ctx, sink| ctx.merge_fanout_branch(&session_id, &branch_id, sink).await?;
    #[serde(rename_all = "camelCase")] direct "discard_fanout", DiscardFanout { session_id: String } => |ctx, sink| ctx.discard_fanout(&session_id, sink).await?;
    #[serde(rename_all = "camelCase")] direct "list_queued_messages", ListQueuedMessages { conversation_id: String } => |ctx| ctx.store.list_message_queue(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "enqueue_message", EnqueueMessage {
        conversation_id: String,
        content: String,
        #[serde(default)] attachments: Vec<Attachment>,
    } => |ctx, sink| ctx.enqueue_message(&conversation_id, &content, &attachments, sink)?;
    #[serde(rename_all = "camelCase")] direct "update_queued_message", UpdateQueuedMessage { message_id: String, content: String } => |ctx, sink| {
        let updated = ctx.store.update_queued_message(&message_id, &content)?;
        ctx.pi.emit_queue_snapshot(&updated.conversation_id, sink.as_ref());
        updated
    };
    #[serde(rename_all = "camelCase")] direct "delete_queued_message", DeleteQueuedMessage { message_id: String } => |ctx, sink| {
        ctx.store
            .delete_queued_message(&message_id)?
            .map(|cid| ctx.pi.emit_queue_snapshot(&cid, sink.as_ref()))
            .is_some()
    };
    #[serde(rename_all = "camelCase")] direct "resume_message_queue", ResumeMessageQueue { conversation_id: String } => |ctx, sink| ctx.resume_message_queue(&conversation_id, sink)?;
    #[serde(rename_all = "camelCase")] direct "inject_run_message", InjectRunMessage {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] run_id: Option<String>,
        content: String,
        #[serde(default)] #[ts(optional = nullable)] queued_message_id: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] delivery_mode: Option<PiQueueDeliveryMode>,
    } => |ctx, sink| UntypedJson(ctx.pi.inject_run_message(&conversation_id, run_id.as_deref(), content, queued_message_id.as_deref(), delivery_mode.unwrap_or(PiQueueDeliveryMode::Steer), Some(ctx.build_ssh_bridge_callback()), sink).await?);
    #[serde(rename_all = "camelCase")] direct "clear_run_queue", ClearRunQueue { conversation_id: String } => |ctx, sink| ctx.pi.clear_run_queue(&conversation_id, sink).await?;
    #[serde(rename_all = "camelCase")] blocking "list_conversation_tool_calls", ListConversationToolCalls { conversation_id: String } => |ctx| ctx.pi.list_conversation_tool_calls(&conversation_id)?;
    #[serde(rename_all = "camelCase")] direct "run_user_bash", RunUserBash {
        conversation_id: String,
        command: String,
        #[serde(default)] exclude_from_context: bool,
    } => |ctx, sink| {
        let term = ctx.execute_terminal_command(TerminalExecRequest { exec_id: None, conversation_id: Some(conversation_id.clone()), cwd: None, command: command.clone(), timeout_secs: Some(120) }, sink).await?;
        ctx.pi.record_user_bash_result(&conversation_id, &command, term, exclude_from_context)?
    };
    #[serde(rename_all = "camelCase")] direct "export_pi_session_html", ExportPiSessionHtml { conversation_id: String } => |ctx| ctx.pi.export_pi_session_html(&conversation_id).await?;
    #[serde(rename_all = "camelCase")] blocking "list_pi_skills", ListPiSkills {
        #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>,
    } => |ctx| ctx.pi.list_pi_skills(conversation_id.as_deref())?;
    direct "get_computer_status", GetComputerStatus => |ctx| ctx.desktop_driver()?.status().await?, desktop_only;
    #[serde(rename_all = "camelCase")] direct "list_computer_windows", ListComputerWindows {
        #[serde(default)] #[ts(optional = nullable)] app: Option<String>,
    } => |ctx| list_permitted_computer_windows(ctx.desktop_driver()?.as_ref(), app.as_deref(), None).await?, desktop_only;
    #[serde(rename_all = "camelCase")] direct "snapshot_computer", SnapshotComputer { req: ComputerSnapshotRequest } => |ctx, sink| ctx.snapshot_computer(req, sink).await?, desktop_only;
    #[serde(rename_all = "camelCase")] direct "capture_computer_screenshot", CaptureComputerScreenshot { req: ComputerScreenshotRequest } => |ctx, sink| ctx.capture_computer_screenshot(req, sink).await?, desktop_only;
    #[serde(rename_all = "camelCase")] direct "execute_computer_action", ExecuteComputerAction {
        #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>,
        req: ComputerActionRequest,
    } => |ctx, sink| ctx.execute_computer_action(conversation_id.as_deref(), req, sink).await?, desktop_only;
    direct "stop_computer_control", StopComputerControl => |ctx| {
        let _driver = ctx.desktop_driver()?;
        ctx.pi.stop_computer_control().await?
    }, desktop_only;
    #[serde(rename_all = "camelCase")] direct "browse_local_directories", BrowseLocalDirectories {
        #[serde(default)] #[ts(optional = nullable)] path: Option<String>,
    } => |ctx| ctx.browse_local_directories(path.as_deref()).await?;
    direct "pick_native_folder", PickNativeFolder => |ctx| ctx.pick_native_folder().await?, desktop_only;
    direct "check_narration_engine", CheckNarrationEngine => |ctx| { let _ctx = ctx; check_narration()? };
    #[serde(rename_all = "camelCase")] direct "render_narration", RenderNarration { text: String } => |ctx| { let _ctx = ctx; render_narration(&text).await? };
    direct "check_transcription_engine", CheckTranscriptionEngine => |ctx| { let _ctx = ctx; check_transcription()? };
    #[serde(rename_all = "camelCase")] direct "transcribe_audio", TranscribeAudio { wav: String } => |ctx| {
        let _ctx = ctx;
        drivers::transcription::transcribe_base64(&wav)
            .await
            .inspect_err(|err| tracing::warn!(code = %err.code(), error = %err, "Offline transcription failed"))?
    };
    direct "check_video_encoder", CheckVideoEncoder => |ctx| { let _ctx = ctx; check_video_encoder().await? };
    #[serde(rename_all = "camelCase")] direct "begin_video_export", BeginVideoExport { image_count: u32, total_millis: u32 } => |ctx| {
        ctx.video_exports
            .begin(image_count, total_millis)
            .inspect_err(|err| log_video_err(err, "Video export could not start"))?
    };
    #[serde(rename_all = "camelCase")] direct "append_video_frame", AppendVideoFrame {
        export_id: String,
        millis: u32,
        /// The studio's 1280 × 720 canvas as a base64 PNG.
        png: String,
    } => |ctx| {
        ctx.video_exports
            .append_png(&export_id, millis, &png)
            .inspect_err(|err| log_video_err(err, "Video export refused an image"))?
    };
    #[serde(rename_all = "camelCase")] direct "finish_video_export", FinishVideoExport { export_id: String } => |ctx| {
        let mp4 = ctx
            .video_exports
            .finish(&export_id)
            .await
            .inspect_err(|err| log_video_err(err, "Video export failed"))?;
        encode_b64(mp4)
    };
    #[serde(rename_all = "camelCase")] direct "cancel_video_export", CancelVideoExport { export_id: String } => |ctx| ctx.video_exports.cancel(&export_id)?;
    direct "noexp_account_status", NoexpAccountStatus => |ctx| ctx.account.status(Arc::clone(&ctx.store)).await?;
    direct "noexp_account_refresh", NoexpAccountRefresh => |ctx| ctx.account.refresh_summary(Arc::clone(&ctx.store)).await?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "noexp_account_setup", NoexpAccountSetup { device_name: String } => |ctx| {
        let name = crate::account::validate_device_name(&device_name)?;
        ctx.account.setup(Arc::clone(&ctx.store), &name).await?
    }, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "noexp_sign_out", NoexpSignOut { clear_app_key: bool } => |ctx| ctx.account.sign_out(Arc::clone(&ctx.store), clear_app_key).await?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "noexp_sign_in_start", NoexpSignInStart { device_name: String, callback_copy: crate::account::CallbackCopy } => |ctx, sink, source| ctx.noexp_sign_in_start(&device_name, callback_copy, source, sink).await?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "noexp_sign_in_cancel", NoexpSignInCancel { login_id: String } => |ctx| ctx.account.cancel(&login_id)?, loopback_peer_only;
    #[serde(rename_all = "camelCase")] direct "noexp_sign_in_open", NoexpSignInOpen { login_id: String } => |ctx| ctx.account.reopen(&login_id).await?, desktop_only;
    #[serde(rename_all = "camelCase")] direct "open_noexp_page", OpenNoexpPage { page: crate::account::GatewayPage } => |ctx| {
        let _ctx = ctx;
        drivers::open_https_url(&page.url()).await?
    }, desktop_only;
    #[serde(rename_all = "camelCase")] direct "list_workspace_mentions", ListWorkspaceMentions { conversation_id: String } => |ctx| ctx.list_workspace_mentions(&conversation_id).await?;
    #[serde(rename_all = "camelCase")] direct "read_workspace_mention", ReadWorkspaceMention { conversation_id: String, target: MentionTarget } => |ctx| ctx.read_workspace_mention(&conversation_id, target).await?;
    #[serde(rename_all = "camelCase")] direct "list_workspace_entries", ListWorkspaceEntries {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] rel_dir: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] committed: Option<bool>,
    } => |ctx, sink| if committed == Some(true) {
        ctx.list_committed_entries(&conversation_id, rel_dir.as_deref().unwrap_or("")).await?
    } else {
        ctx.list_workspace_entries(&conversation_id, rel_dir.as_deref(), sink.as_ref()).await?
    };
    #[serde(rename_all = "camelCase")] direct "read_workspace_file", ReadWorkspaceFile {
        conversation_id: String,
        rel_path: String,
        #[serde(default)] #[ts(optional = nullable)] committed: Option<bool>,
    } => |ctx, sink| if committed == Some(true) {
        ctx.read_committed_file(&conversation_id, &rel_path).await?
    } else {
        ctx.read_workspace_file(&conversation_id, &rel_path, sink.as_ref()).await?
    };
    #[serde(rename_all = "camelCase")] direct "write_workspace_file", WriteWorkspaceFile {
        conversation_id: String,
        rel_path: String,
        content: String,
        #[serde(default)] #[ts(optional = nullable)] expected_revision: Option<String>,
    } => |ctx, sink| ctx.write_workspace_file(&conversation_id, &rel_path, content, expected_revision.as_deref(), sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "mutate_workspace_entry", MutateWorkspaceEntry {
        conversation_id: String,
        op: WorkspaceEntryOp,
        rel_path: String,
        #[serde(default)] #[ts(optional = nullable)] target_rel_path: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] confirm_recursive: Option<bool>,
    } => |ctx, sink| ctx.mutate_workspace_entry(&conversation_id, op, &rel_path, target_rel_path.as_deref(), confirm_recursive == Some(true), sink.as_ref()).await?;
    #[serde(rename_all = "camelCase")] direct "init_workspace_git", InitWorkspaceGit { conversation_id: String } => |ctx, sink| ctx.init_workspace_git(&conversation_id, sink.as_ref()).await?;
}

#[derive(Debug)]
struct WireNameProbe(Option<&'static [&'static str]>);

impl fmt::Display for WireNameProbe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("command wire-name probe")
    }
}
impl std::error::Error for WireNameProbe {}
impl serde::de::Error for WireNameProbe {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Self(None)
    }
    fn unknown_variant(_variant: &str, expected: &'static [&'static str]) -> Self {
        Self(Some(expected))
    }
}

fn command_wire_names() -> AppResult<&'static [&'static str]> {
    let probe = MapDeserializer::<_, WireNameProbe>::new(std::iter::once(("cmd", "")));
    match Command::deserialize(probe) {
        Err(WireNameProbe(Some(names))) => Ok(names),
        _ => Err(AppError::bug(
            "APP-010",
            "Could not read the Command wire names from its Deserialize impl",
            file!(),
            line!(),
        )),
    }
}

fn registry_violation(detail: String) -> AppError {
    AppError::bug(
        "APP-010",
        format!("Command registry invariant violated: {detail}"),
        file!(),
        line!(),
    )
}

fn validate_entries(entries: &[CommandEntry], wire_names: &[&str]) -> AppResult<()> {
    let mut seen: HashSet<&str> = HashSet::with_capacity(wire_names.len());
    let wire: HashSet<&str> = wire_names.iter().copied().collect();
    for entry in entries {
        if entry.name.trim().is_empty() {
            return Err(registry_violation("empty command name entry".to_string()));
        }
        if !seen.insert(entry.name) {
            return Err(registry_violation(format!(
                "duplicate command name '{}'",
                entry.name
            )));
        }
        if !wire.contains(entry.name) {
            return Err(registry_violation(format!(
                "'{}' is not a Command wire name",
                entry.name
            )));
        }
    }
    for name in wire_names {
        if !seen.contains(name) {
            return Err(registry_violation(format!(
                "Command variant '{name}' is not declared in the command registry"
            )));
        }
    }
    Ok(())
}

static COMMAND_INDEX: OnceLock<HashMap<&'static str, &'static CommandEntry>> = OnceLock::new();

pub fn validate_command_registry() -> AppResult<()> {
    let validation =
        command_wire_names().and_then(|wire_names| validate_entries(COMMAND_ENTRIES, wire_names));
    debug_assert!(
        validation.is_ok(),
        "APP-010: command registry invariant violated: {:?}",
        validation.as_ref().err()
    );
    validation?;
    COMMAND_INDEX.get_or_init(|| COMMAND_ENTRIES.iter().map(|e| (e.name, e)).collect());
    Ok(())
}

fn command_index() -> AppResult<&'static HashMap<&'static str, &'static CommandEntry>> {
    if let Some(map) = COMMAND_INDEX.get() {
        return Ok(map);
    }
    validate_command_registry()?;
    COMMAND_INDEX.get().ok_or_else(|| {
        AppError::bug(
            "APP-010",
            "Command dispatch index failed to initialize",
            file!(),
            line!(),
        )
    })
}

fn lookup_command(name: &str, source: CommandSource) -> AppResult<Option<CommandHandler>> {
    let Some(entry) = command_index()?
        .get(name)
        .filter(|entry| matches!(source, CommandSource::Native) || entry.available_over_http)
    else {
        return Ok(None);
    };
    if entry.loopback_peer_only {
        source.require_loopback(name)?;
    }
    Ok(Some(entry.handler))
}

pub async fn dispatch_command(
    ctx: &AppContext,
    cmd: Command,
    sink: Arc<dyn EventSink>,
) -> AppResult<Value> {
    let name = command_name(&cmd).ok_or_else(|| {
        registry_violation("a Command variant is not declared in the command registry".to_string())
    })?;
    let handler = lookup_command(name, CommandSource::Native)?
        .ok_or_else(|| AppError::NotFound(format!("Unknown command: {name}")))?;
    let started = std::time::Instant::now();
    let (conversation_id, run_id) = diagnostics::command_ids(&cmd);
    let (conversation_id, run_id) = (
        conversation_id.map(str::to_owned),
        run_id.map(str::to_owned),
    );
    let result = handler(ctx, cmd, sink, CommandSource::Native).await;
    diagnostics::record_failure(
        &result,
        name,
        CommandSource::Native,
        conversation_id.as_deref(),
        run_id.as_deref(),
        started,
    );
    result
}

pub(crate) async fn dispatch_raw_command(
    ctx: &AppContext,
    payload: Value,
    source: CommandSource,
    sink: Arc<dyn EventSink>,
) -> AppResult<Value> {
    let started = std::time::Instant::now();
    let name = payload
        .get("cmd")
        .and_then(Value::as_str)
        .and_then(|name| COMMAND_ENTRIES.iter().find(|entry| entry.name == name))
        .map(|entry| entry.name)
        .unwrap_or("<unknown>");
    let args = payload.get("args").unwrap_or(&Value::Null);
    let args = args.get("req").unwrap_or(args);
    let conversation_id = args
        .get("conversationId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let run_id = args.get("runId").and_then(Value::as_str).map(str::to_owned);
    let result = async {
        let cmd_name = payload.get("cmd").and_then(Value::as_str).ok_or_else(|| {
            AppError::InvalidInput("Missing string field 'cmd'; expected {\"cmd\":\"get_config\"} or {\"cmd\":\"COMMAND\",\"args\":{...}}. Add the command name and retry".into())
        })?;
        let handler = lookup_command(cmd_name, source)?
            .ok_or_else(|| AppError::NotFound(format!("Unknown command: {cmd_name}; send a supported command name, for example get_config, list_conversations or get_conversation_tree")))?;
        let parsed: Command = serde_json::from_value(payload).map_err(|err| {
            AppError::InvalidInput(format!("Invalid arguments for command '{name}': {err}. Supply the named field in the args object and retry"))
        })?;
        handler(ctx, parsed, sink, source).await
    }.await;
    diagnostics::record_failure(
        &result,
        name,
        source,
        conversation_id.as_deref(),
        run_id.as_deref(),
        started,
    );
    result
}

#[cfg(test)]
#[path = "command_registry/result_types_tests.rs"]
mod result_types;

#[cfg(test)]
mod tests;
