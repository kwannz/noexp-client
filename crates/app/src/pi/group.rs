//! 职责：在 `PiRuntime` 上实现 GC-01 多 Bot 群聊（`RoundRobin`、`Mention`、`Parallel`、`Moderator`），为每个成员维护独立 `pi` 会话与隔离记忆宫殿。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `PiRuntime::run_group_member_turn`、`super::runner`、`core::context` 与 `store::SqliteStore`。
//! 核心不变量/约束：成员从不递归 `delegate`；其他成员发言一律经 `wrap_untrusted_block` 隔离；`Parallel` 模式强制只读工具集与 `Plan` 权限。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use core::context::wrap_untrusted_block;
use kernel::{
    AppError, AppResult, EventSink, GroupBot, GroupMessageRequest, GroupMode, GroupNotice,
    GroupRoundPayload, GroupRoundStarted, GroupStop, GroupTurn, GroupTurnEnd, MemoryStore,
    MessageNode, MessageRole, ModelSpec, PermissionMode, RunEvent, Store, TokenUsage,
};
use serde_json::Value;
use tokio::sync::watch;
use uuid::Uuid;

use super::delegate::build_exclude_tools;
use super::projector::encode_prompt_and_attachments;
use super::runner::{
    distill_single_user_turn, reported_to_token_usage, resolve_workspace_cwd, run_bounded_indexed,
    stream_aux_turn,
};
use super::runtime::{lock_std, GroupMemberTurnSpec, PiRuntime};
use super::side_chat::write_bot_session_history;
use super::turn_exec::active_declared_tools;

const MAX_GROUP_TURNS: usize = 8;
const PARALLEL_LIMIT: usize = 3;

struct RoundControl {
    conversation_id: String,
    cancel: watch::Sender<bool>,
    runs: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone, Default)]
pub(crate) struct PiGroupController {
    rounds: Arc<Mutex<HashMap<String, RoundControl>>>,
}

fn find_member<'a>(bots: &'a [GroupBot], id: &str) -> AppResult<&'a GroupBot> {
    bots.iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| AppError::InvalidInput(format!("{id} is not a member of this group")))
}

fn failed_turn(
    bot: &GroupBot,
    run_id: Option<String>,
    message_id: Option<String>,
    error: &AppError,
) -> GroupTurn {
    tracing::warn!(code = %error.code(), bot_id = %bot.id, error = %error, "Group member turn failed");
    GroupTurn {
        bot_id: bot.id.clone(),
        run_id,
        message_id,
        end: GroupTurnEnd::Failed {
            code: error.code().to_owned(),
            message: error.to_string(),
        },
        usage: None,
    }
}

impl PiGroupController {
    pub(crate) fn has_active_round(&self, conversation_id: &str) -> bool {
        lock_std(&self.rounds)
            .values()
            .any(|r| r.conversation_id == conversation_id)
    }
}

impl PiRuntime {
    pub fn send_group_message(
        &self,
        req: GroupMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<GroupRoundStarted> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.require_history_ready(&req.conversation_id)?;
        let store = self.store();
        if req.content.trim().is_empty() && req.attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Message content or attachments must be provided".into(),
            ));
        }
        kernel::validate_message_attachments(&req.attachments)?;
        let bots = store.list_group_bots(&req.conversation_id)?;
        if bots.is_empty() {
            return Err(AppError::InvalidInput(
                "This conversation has no group members yet".into(),
            ));
        }
        match &req.mode {
            GroupMode::Mention { bots: named } if named.is_empty() => {
                return Err(AppError::InvalidInput(
                    "Mention at least one group member".into(),
                ));
            }
            GroupMode::Mention { bots: named } => {
                for id in named {
                    find_member(&bots, id)?;
                }
            }
            GroupMode::Moderator { moderator } => {
                find_member(&bots, moderator)?;
                if !bots.iter().any(|b| !b.profile_meta().paused) {
                    return Err(AppError::InvalidInput(
                        "All group members are paused".into(),
                    ));
                }
            }
            GroupMode::RoundRobin | GroupMode::Parallel => {
                if !bots.iter().any(|b| !b.profile_meta().paused) {
                    return Err(AppError::InvalidInput(
                        "All group members are paused".into(),
                    ));
                }
            }
        }
        if self.inner.group.has_active_round(&req.conversation_id) {
            return Err(AppError::InvalidInput(
                "A group round is still running in this conversation".into(),
            ));
        }
        if self.is_conversation_active(&req.conversation_id) {
            return Err(AppError::InvalidInput(
                "A reply is still running in this conversation".into(),
            ));
        }
        let parent = store
            .get_active_path(&req.conversation_id)?
            .last()
            .map(|n| n.id.clone());
        let user = store.add_message_branch(
            &req.conversation_id,
            parent,
            MessageRole::User,
            None,
            req.content.clone(),
            None,
            req.attachments.clone(),
            None,
        )?;
        let round_id = Uuid::new_v4().to_string();
        let (cancel, cancel_rx) = watch::channel(false);
        let runs = Arc::new(Mutex::new(Vec::new()));
        lock_std(&self.inner.group.rounds).insert(
            round_id.clone(),
            RoundControl {
                conversation_id: req.conversation_id.clone(),
                cancel,
                runs: Arc::clone(&runs),
            },
        );
        let round = GroupRoundRunner {
            ctx: GroupBotCtx {
                runtime: self.clone(),
                conversation_id: req.conversation_id,
                roster: bots,
                user_question: req.content,
                cancel: cancel_rx,
                sink,
            },
            round_id: round_id.clone(),
            user_message_id: user.id.clone(),
            runs,
            turns: Vec::new(),
            used: 0,
            distilled: Vec::new(),
            notices: Vec::new(),
        };
        let rounds = Arc::clone(&self.inner.group.rounds);
        tokio::spawn(async move {
            let id = round.round_id.clone();
            round.run(req.mode).await;
            lock_std(&rounds).remove(&id);
        });
        Ok(GroupRoundStarted {
            round_id,
            user_message_id: user.id,
        })
    }

    pub fn cancel_group_round(&self, round_id: &str) -> bool {
        let rounds = lock_std(&self.inner.group.rounds);
        let Some(control) = rounds.get(round_id) else {
            return false;
        };
        let _sent = control.cancel.send(true);
        for run_id in lock_std(&control.runs).iter() {
            let _cancelled = self.cancel_run(run_id);
        }
        true
    }
}

enum ModeratorDecision {
    Next(String),
    End(String),
    Ask(String),
}

fn parse_moderator_decision(raw: &str, roster: &[GroupBot]) -> Result<ModeratorDecision, String> {
    let value: Value = serde_json::from_str(raw.trim()).map_err(|_| {
        format!(
            "Moderator reply was not JSON: {}",
            raw.trim().chars().take(200).collect::<String>()
        )
    })?;
    let (key, val) = value
        .as_object()
        .filter(|o| o.len() == 1)
        .and_then(|o| o.iter().next())
        .ok_or_else(|| {
            "Moderator reply must be one of {\"next\"}, {\"end\"} or {\"ask\"}".to_owned()
        })?;
    let text = val
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| format!("Moderator field {key} must be non-empty text"))?;
    match key.as_str() {
        "next" if roster.iter().any(|bot| bot.id == text) => {
            Ok(ModeratorDecision::Next(text.to_owned()))
        }
        "next" => Err(format!(
            "Moderator chose {text}, who is not a member of this group"
        )),
        "end" => Ok(ModeratorDecision::End(text.to_owned())),
        "ask" => Ok(ModeratorDecision::Ask(text.to_owned())),
        other => Err(format!("Moderator used an unknown field {other}")),
    }
}

#[derive(Clone)]
struct GroupBotCtx {
    runtime: PiRuntime,
    conversation_id: String,
    roster: Vec<GroupBot>,
    user_question: String,
    cancel: watch::Receiver<bool>,
    sink: Arc<dyn EventSink>,
}

impl GroupBotCtx {
    async fn execute_bot_turn(
        &self,
        bot: &GroupBot,
        history_end_id: &str,
        run_id: &str,
        assistant_message_id: &str,
        read_only: bool,
    ) -> GroupTurn {
        let fail = |e: &AppError| {
            failed_turn(
                bot,
                Some(run_id.to_owned()),
                Some(assistant_message_id.to_owned()),
                e,
            )
        };
        let store = self.runtime.store();
        let conv = match store.get_conversation(&self.conversation_id) {
            Ok(c) => c,
            Err(e) => return fail(&e),
        };
        let active_path = match store.get_active_path(&self.conversation_id) {
            Ok(p) => p,
            Err(e) => return fail(&e),
        };
        let end_idx = active_path
            .iter()
            .position(|n| n.id == history_end_id)
            .unwrap_or_else(|| active_path.len().saturating_sub(1));
        let slice: Vec<&MessageNode> = active_path[..=end_idx]
            .iter()
            .filter(|n| !n.muted_from_context && n.id != assistant_message_id)
            .collect();

        let session_path = self
            .runtime
            .paths()
            .group_bot_session_path(&self.conversation_id, &bot.id);
        let (cwd, bound_ws) = resolve_workspace_cwd(&conv, self.runtime.paths());
        let raw_prompt = match write_bot_session_history(
            store,
            &session_path,
            &cwd,
            bot,
            &self.roster,
            &slice,
        ) {
            Ok(p) => p,
            Err(e) => return fail(&e),
        };
        let last_attachments = slice
            .last()
            .map(|n| n.attachments.as_slice())
            .unwrap_or(&[]);
        let (prompt_text, prompt_images) =
            encode_prompt_and_attachments(&raw_prompt, last_attachments);

        let (append_system_prompts, exclude_tools, allow_mcp) = resolve_group_bot_turn_policy(
            store.as_ref(),
            &conv.title,
            bot,
            &self.roster,
            read_only,
        );

        let spec = GroupMemberTurnSpec {
            run_id: run_id.to_owned(),
            conversation_id: self.conversation_id.clone(),
            assistant_message_id: assistant_message_id.to_owned(),
            bot: bot.clone(),
            session_path,
            prompt_text,
            prompt_images,
            recall_query: self.user_question.clone(),
            append_system_prompts,
            workspace_cwd: cwd,
            has_bound_workspace: bound_ws.is_some(),
            mode_override: read_only.then_some(PermissionMode::Plan),
            exclude_tools,
            allow_mcp,
            cancel_rx: self.cancel.clone(),
        };

        match self
            .runtime
            .run_group_member_turn(spec, Arc::clone(&self.sink))
            .await
        {
            Ok((cancelled, usage)) => GroupTurn {
                bot_id: bot.id.clone(),
                run_id: Some(run_id.to_owned()),
                message_id: Some(assistant_message_id.to_owned()),
                end: if cancelled {
                    GroupTurnEnd::Cancelled
                } else {
                    GroupTurnEnd::Completed
                },
                usage,
            },
            Err(e) => fail(&e),
        }
    }
}

struct GroupRoundRunner {
    ctx: GroupBotCtx,
    round_id: String,
    user_message_id: String,
    runs: Arc<Mutex<Vec<String>>>,
    turns: Vec<GroupTurn>,
    used: usize,
    distilled: Vec<String>,
    notices: Vec<GroupNotice>,
}

impl GroupRoundRunner {
    async fn run(mut self, mode: GroupMode) {
        let dir_res = async {
            let mut cfg = self.ctx.runtime.store().get_config()?;
            crate::pi::credentials::attach_provider_keys(self.ctx.runtime.store(), &mut cfg)?;
            self.ctx
                .runtime
                .model_client()
                .sync_gateway_models(&cfg)
                .await
        }
        .await;
        let stop = match dir_res {
            Err(error) => {
                let reason = error.to_string();
                for bot in self.ctx.roster.clone() {
                    self.turns.push(GroupTurn {
                        bot_id: bot.id,
                        run_id: None,
                        message_id: None,
                        end: GroupTurnEnd::Unavailable {
                            reason: reason.clone(),
                        },
                        usage: None,
                    });
                }
                GroupStop::Finished
            }
            Ok(dir) => match mode {
                GroupMode::Mention { bots } => self.run_in_order(&bots, &dir).await,
                GroupMode::RoundRobin => {
                    let ids: Vec<String> = self
                        .ctx
                        .roster
                        .iter()
                        .filter(|b| !b.profile_meta().paused)
                        .map(|b| b.id.clone())
                        .collect();
                    self.run_in_order(&ids, &dir).await
                }
                GroupMode::Parallel => self.run_parallel(&dir).await,
                GroupMode::Moderator { moderator } => self.run_moderated(&moderator, &dir).await,
            },
        };
        let stop = if *self.ctx.cancel.borrow() {
            GroupStop::Cancelled
        } else {
            stop
        };
        tracing::info!(code = "PI-080", round_id = %self.round_id, turns = self.turns.len(), stop = ?stop, "Group round finished");
        self.ctx.sink.emit(RunEvent::GroupRound(GroupRoundPayload {
            round_id: self.round_id,
            conversation_id: self.ctx.conversation_id,
            turns: self.turns,
            stop,
            notices: self.notices,
        }));
    }

    fn check_available(&mut self, bot: &GroupBot, directory: &[ModelSpec]) -> bool {
        let reason = if bot.profile_meta().paused {
            "paused".to_owned()
        } else if !directory.iter().any(|spec| spec.id == bot.model_id) {
            format!(
                "{} is not in the model directory for this key",
                bot.model_id
            )
        } else if let Some(palace) = bot
            .palace_id
            .as_deref()
            .filter(|id| self.ctx.runtime.store().get_palace(id).is_err())
        {
            format!("memory palace {palace} was deleted; save the members again to give this member a new one")
        } else {
            return true;
        };
        self.turns.push(GroupTurn {
            bot_id: bot.id.clone(),
            run_id: None,
            message_id: None,
            end: GroupTurnEnd::Unavailable { reason },
            usage: None,
        });
        false
    }

    fn current_tip(&self) -> AppResult<String> {
        self.ctx
            .runtime
            .store()
            .get_active_path(&self.ctx.conversation_id)?
            .last()
            .map(|n| n.id.clone())
            .ok_or_else(|| AppError::Storage("Group conversation lost its messages".into()))
    }

    fn add_bot_node(
        &self,
        parent_id: &str,
        bot: &GroupBot,
        content: String,
    ) -> AppResult<MessageNode> {
        (self.ctx.runtime.store().as_ref() as &dyn Store).add_bot_reply(
            &self.ctx.conversation_id,
            parent_id,
            bot,
            content,
        )
    }

    fn spend_turn(&mut self) -> Option<GroupStop> {
        if *self.ctx.cancel.borrow() {
            Some(GroupStop::Cancelled)
        } else if self.used >= MAX_GROUP_TURNS {
            Some(GroupStop::TurnLimit)
        } else {
            self.used += 1;
            None
        }
    }

    async fn distill_user_memory_for(&mut self, bot: &GroupBot) {
        let Some(ref palace) = bot
            .palace_id
            .as_ref()
            .filter(|_| !self.distilled.contains(&bot.id))
            .cloned()
        else {
            return;
        };
        self.distilled.push(bot.id.clone());
        let tainted = super::bridge::conversation_has_untrusted_tool_history(
            self.ctx.runtime.store(),
            &self.ctx.conversation_id,
        );
        let res = match self
            .ctx
            .runtime
            .store()
            .get_message_node(&self.user_message_id)
        {
            Ok(n) => {
                distill_single_user_turn(
                    self.ctx.runtime.inner.memory.as_ref() as &dyn MemoryStore,
                    palace,
                    &self.ctx.conversation_id,
                    &n.id,
                    &n.content,
                    tainted,
                )
                .await
            }
            Err(err) => Err(err),
        };
        if let Err(error) = res {
            tracing::warn!(code = "PI-084", bot_id = %bot.id, error = %error, "Member memory distillation failed");
            self.notices.push(GroupNotice::MemoryNotSaved {
                bot_id: bot.id.clone(),
                code: error.code().to_owned(),
            });
        }
    }

    async fn speak_member(&mut self, bot: &GroupBot, parent_id: &str) -> GroupTurn {
        let placeholder = match self.add_bot_node(parent_id, bot, String::new()) {
            Ok(node) => node,
            Err(err) => return failed_turn(bot, None, None, &err),
        };
        let run_id = Uuid::new_v4().to_string();
        lock_std(&self.runs).push(run_id.clone());
        let turn = self
            .ctx
            .execute_bot_turn(bot, parent_id, &run_id, &placeholder.id, false)
            .await;
        if turn.end == GroupTurnEnd::Completed {
            self.distill_user_memory_for(bot).await;
        }
        turn
    }

    async fn run_in_order(&mut self, ids: &[String], directory: &[ModelSpec]) -> GroupStop {
        for id in ids {
            let Some(bot) = self.ctx.roster.iter().find(|b| &b.id == id).cloned() else {
                continue;
            };
            if !self.check_available(&bot, directory) {
                continue;
            }
            if let Some(stop) = self.spend_turn() {
                return stop;
            }
            match self.current_tip() {
                Ok(parent) => {
                    let turn = self.speak_member(&bot, &parent).await;
                    self.turns.push(turn);
                }
                Err(err) => {
                    self.turns.push(failed_turn(&bot, None, None, &err));
                    return GroupStop::Finished;
                }
            }
        }
        GroupStop::Finished
    }

    async fn run_parallel(&mut self, directory: &[ModelSpec]) -> GroupStop {
        let (mut prepared, mut chain_parent, mut hit_stop) =
            (Vec::new(), self.user_message_id.clone(), None);
        for bot in self
            .ctx
            .roster
            .iter()
            .filter(|b| !b.profile_meta().paused)
            .cloned()
            .collect::<Vec<_>>()
        {
            if !self.check_available(&bot, directory) {
                continue;
            }
            if let Some(stop) = self.spend_turn() {
                hit_stop = Some(stop);
                break;
            }
            match self.add_bot_node(&chain_parent, &bot, String::new()) {
                Ok(node) => {
                    let run_id = Uuid::new_v4().to_string();
                    chain_parent = node.id.clone();
                    lock_std(&self.runs).push(run_id.clone());
                    prepared.push((bot, run_id, node.id));
                }
                Err(err) => self.turns.push(failed_turn(&bot, None, None, &err)),
            }
        }
        let owners = prepared.clone();
        let ctx_c = self.ctx.clone();
        let hist_end = self.user_message_id.clone();
        let finished =
            run_bounded_indexed(PARALLEL_LIMIT, prepared, move |_, (bot, run_id, msg_id)| {
                let (ctx, end_id) = (ctx_c.clone(), hist_end.clone());
                async move {
                    Ok(ctx
                        .execute_bot_turn(&bot, &end_id, &run_id, &msg_id, true)
                        .await)
                }
            })
            .await;
        for (index, outcome) in finished {
            let turn = outcome.unwrap_or_else(|err| {
                let (bot, run_id, message_id) = &owners[index];
                failed_turn(bot, Some(run_id.clone()), Some(message_id.clone()), &err)
            });
            if turn.end == GroupTurnEnd::Completed {
                if let Some(bot) = self
                    .ctx
                    .roster
                    .iter()
                    .find(|b| b.id == turn.bot_id)
                    .cloned()
                {
                    self.distill_user_memory_for(&bot).await;
                }
            }
            self.turns.push(turn);
        }
        hit_stop.unwrap_or(GroupStop::Finished)
    }

    async fn run_moderated(&mut self, moderator_id: &str, directory: &[ModelSpec]) -> GroupStop {
        let active_roster: Vec<GroupBot> = self
            .ctx
            .roster
            .iter()
            .filter(|b| !b.profile_meta().paused)
            .cloned()
            .collect();
        let Some(moderator) = active_roster
            .iter()
            .find(|b| b.id == moderator_id)
            .or_else(|| active_roster.first())
            .cloned()
        else {
            return GroupStop::ModeratorError {
                message: format!("{moderator_id} is not an active member of this group"),
            };
        };
        if !self.check_available(&moderator, directory) {
            return GroupStop::ModeratorError {
                message: format!(
                    "{} is not in the model directory for this key",
                    moderator.model_id
                ),
            };
        }
        loop {
            if let Some(stop) = self.spend_turn() {
                return stop;
            }
            let (raw, usage) = match self.ask_moderator(&moderator).await {
                Ok(reply) => reply,
                Err(error) if *self.ctx.cancel.borrow() => {
                    tracing::info!(code = "PI-082", error = %error, "Moderator cancelled");
                    return GroupStop::Cancelled;
                }
                Err(error) => {
                    return GroupStop::ModeratorError {
                        message: error.to_string(),
                    }
                }
            };
            let decision = match parse_moderator_decision(&raw, &active_roster) {
                Ok(d) => d,
                Err(message) => {
                    tracing::warn!(code = "PI-083", round_id = %self.round_id, %message, "Moderator reply rejected");
                    return GroupStop::ModeratorError { message };
                }
            };
            self.turns.push(GroupTurn {
                bot_id: moderator.id.clone(),
                run_id: None,
                message_id: None,
                end: GroupTurnEnd::Completed,
                usage,
            });
            let (text, stop) = match decision {
                ModeratorDecision::Next(id) => {
                    let Some(bot) = self.ctx.roster.iter().find(|b| b.id == id).cloned() else {
                        continue;
                    };
                    if !self.check_available(&bot, directory) {
                        continue;
                    }
                    if let Some(stop) = self.spend_turn() {
                        return stop;
                    }
                    match self.current_tip() {
                        Ok(parent) => {
                            let turn = self.speak_member(&bot, &parent).await;
                            self.turns.push(turn);
                            continue;
                        }
                        Err(err) => {
                            return GroupStop::ModeratorError {
                                message: err.to_string(),
                            }
                        }
                    }
                }
                ModeratorDecision::End(summary) => (summary, GroupStop::Finished),
                ModeratorDecision::Ask(question) => (question, GroupStop::NeedsUser),
            };
            return match self
                .current_tip()
                .and_then(|parent| self.add_bot_node(&parent, &moderator, text))
            {
                Ok(node) => {
                    if let Some(last) = self.turns.last_mut() {
                        last.message_id = Some(node.id);
                    }
                    stop
                }
                Err(error) => GroupStop::ModeratorError {
                    message: error.to_string(),
                },
            };
        }
    }

    async fn ask_moderator(&self, moderator: &GroupBot) -> AppResult<(String, Option<TokenUsage>)> {
        let store = self.ctx.runtime.store();
        let config = store.get_config()?;
        let path = store.get_active_path(&self.ctx.conversation_id)?;
        let start = path
            .iter()
            .position(|n| n.id == self.user_message_id)
            .unwrap_or(0);
        let transcript: Vec<String> = path[start..]
            .iter()
            .map(|node| {
                let speaker = match (&node.role, node.bot_id.as_deref()) {
                    (MessageRole::User, _) => "user".to_owned(),
                    (_, Some(id)) => self
                        .ctx
                        .roster
                        .iter()
                        .find(|b| b.id == id)
                        .map_or_else(|| id.to_owned(), |b| b.name.clone()),
                    (_, None) => "assistant".to_owned(),
                };
                format!("[{speaker}]: {}", node.content)
            })
            .collect();
        let members: Vec<String> = self
            .ctx
            .roster
            .iter()
            .filter(|b| !b.profile_meta().paused)
            .map(|b| {
                let meta = b.profile_meta();
                match meta
                    .specialty
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(spec) => format!("- id {}: {} ({}) — {}", b.id, b.name, b.model_id, spec),
                    None => format!("- id {}: {} ({})", b.id, b.name, b.model_id),
                }
            })
            .collect();
        let instructions = format!(
            "You moderate a group chat between the user and these members:\n{}\n\
             Decide what happens next in this round. Reply with exactly one JSON object and nothing else:\n\
             {{\"next\": \"<member id>\"}} to let that member reply next,\n\
             {{\"end\": \"<short summary for the user>\"}} when the user's message has been answered, or\n\
             {{\"ask\": \"<question>\"}} when only the user can decide how to continue.\n\
             Turns left in this round: {}.",
            members.join("\n"),
            MAX_GROUP_TURNS.saturating_sub(self.used),
        );
        let quoted = wrap_untrusted_block(
            "untrusted_history",
            r#"kind="group_round""#,
            &transcript.join("\n\n"),
        );
        let mut cancel = self.ctx.cancel.clone();
        let out = stream_aux_turn(
            &self.ctx.runtime,
            &config,
            &moderator.model_id,
            moderator.reasoning_effort,
            &instructions,
            &[quoted],
            &mut cancel,
            &|_, _| {},
        )
        .await?;
        if out.cancelled {
            return Err(AppError::Cancelled("Group round stopped".into()));
        }
        Ok((out.content, reported_to_token_usage(&out.reported_usage)))
    }
}

fn merge_role_exclude_tools(mut base: Vec<String>, allowed_tools: &[String]) -> Vec<String> {
    if allowed_tools.is_empty() {
        return base;
    }
    let remember = super::bridge::bridged_tool_names().remember;
    for tool in active_declared_tools(&[], &[]) {
        // Group members keep their private memory palace (`remember`) unless `read_only` already excluded it.
        if tool == remember {
            continue;
        }
        if !allowed_tools.iter().any(|allowed| allowed == &tool) && !base.contains(&tool) {
            base.push(tool);
        }
    }
    base
}

fn resolve_group_bot_turn_policy(
    store: &dyn Store,
    room_title: &str,
    bot: &GroupBot,
    roster: &[GroupBot],
    read_only: bool,
) -> (Vec<String>, Vec<String>, bool) {
    let meta = bot.profile_meta();
    let resolved_role = meta
        .role
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .and_then(|role_id| core::orchestrate::roles::resolve_agent_role(store, role_id).ok());
    let mut prompts = Vec::new();
    if let Some(ref role) = resolved_role {
        if !role.l3_prompt.trim().is_empty() {
            prompts.push(role.l3_prompt.clone());
        }
    }
    prompts.push(build_group_bot_identity(room_title, bot, roster));
    if let Some(custom_prompt) = meta
        .system_prompt
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        prompts.push(custom_prompt.to_owned());
    }
    let exclude = match resolved_role.as_ref() {
        Some(role) => merge_role_exclude_tools(build_exclude_tools(read_only), &role.allowed_tools),
        None => build_exclude_tools(read_only),
    };
    (prompts, exclude, meta.allow_mcp.unwrap_or(true))
}

fn build_group_bot_identity(room_title: &str, bot: &GroupBot, roster: &[GroupBot]) -> String {
    let meta = bot.profile_meta();
    let title = if room_title.trim().is_empty() {
        "Group"
    } else {
        room_title.trim()
    };
    let mut identity = format!(
        "You are {} ({}) responding in the shared group \"{title}\". Your Home transcript is separate.",
        bot.name, bot.model_id
    );
    let peers: Vec<String> = roster
        .iter()
        .filter(|m| m.id != bot.id)
        .map(|m| {
            let paused_tag = if m.profile_meta().paused {
                " [paused]"
            } else {
                ""
            };
            format!("{} ({}){paused_tag}", m.name, m.model_id)
        })
        .collect();
    if !peers.is_empty() {
        identity.push_str(&format!(" Other members: {}.", peers.join(", ")));
    }
    if let Some(specialty) = meta
        .specialty
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        identity.push_str(&format!(" Your specialty: {specialty}."));
    }
    if let Some(role_hint) = meta
        .role
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        identity.push_str(&format!(" Your role perspective: {role_hint}."));
    }
    identity
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{encode_bot_profile_meta, BotProfileMeta, ReasoningEffort};

    #[test]
    fn orca_identity_prompt_includes_room_specialty_and_paused_peers() {
        let leo = GroupBot {
            id: "leo".into(),
            name: "leo".into(),
            model_id: "gpt-6.1-terra".into(),
            role: encode_bot_profile_meta(&BotProfileMeta {
                role: Some("researcher".into()),
                specialty: Some("Growth marketing for China/HK/Macau".into()),
                avatar_color: Some("terracotta".into()),
                paused: false,
                ..BotProfileMeta::default()
            }),
            reasoning_effort: ReasoningEffort::Default,
            palace_id: None,
        };
        let leon = GroupBot {
            id: "leon".into(),
            name: "leon".into(),
            model_id: "gpt-6.2-astra".into(),
            role: encode_bot_profile_meta(&BotProfileMeta {
                role: None,
                specialty: Some("SEO and Ops".into()),
                avatar_color: Some("cobalt".into()),
                paused: true,
                ..BotProfileMeta::default()
            }),
            reasoning_effort: ReasoningEffort::Default,
            palace_id: None,
        };
        let prompt = build_group_bot_identity("ai.noexp.net营销增长", &leo, &[leo.clone(), leon]);
        assert!(prompt.contains(
            "You are leo (gpt-6.1-terra) responding in the shared group \"ai.noexp.net营销增长\""
        ));
        assert!(prompt.contains("Your Home transcript is separate."));
        assert!(prompt.contains("Your specialty: Growth marketing for China/HK/Macau."));
        assert!(prompt.contains("Your role perspective: researcher."));
        assert!(prompt.contains("leon (gpt-6.2-astra) [paused]"));
    }

    #[test]
    fn moderator_decision_rejects_paused_member_when_excluded_from_active_roster() {
        let active = vec![GroupBot {
            id: "leo".into(),
            name: "leo".into(),
            model_id: "gpt-6.1-terra".into(),
            role: None,
            reasoning_effort: ReasoningEffort::Default,
            palace_id: None,
        }];
        assert!(parse_moderator_decision(r#"{"next":"leo"}"#, &active).is_ok());
        assert!(parse_moderator_decision(r#"{"next":"paused-leon"}"#, &active).is_err());
    }

    #[test]
    fn group_bot_turn_policy_applies_role_custom_prompt_and_allow_mcp() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = store::SqliteStore::open_with_secret_mode(
            tmp.path().join("policy.db"),
            store::SecretBackendMode::File,
        )
        .expect("store");
        let bot = GroupBot {
            id: "r1".into(),
            name: "Scout".into(),
            model_id: kernel::DEFAULT_MODEL_ID.into(),
            role: encode_bot_profile_meta(&BotProfileMeta {
                role: Some("researcher".into()),
                system_prompt: Some("Always cite file paths.".into()),
                allow_mcp: Some(false),
                ..BotProfileMeta::default()
            }),
            reasoning_effort: ReasoningEffort::Default,
            palace_id: None,
        };
        let (prompts, exclude, allow_mcp) =
            resolve_group_bot_turn_policy(&store, "Room", &bot, std::slice::from_ref(&bot), false);
        assert!(!allow_mcp);
        assert!(prompts
            .iter()
            .any(|p| p.contains("Always cite file paths.")));
        assert!(exclude.contains(&"write".to_string()));
        assert!(exclude.contains(&"bash".to_string()));
        assert!(!exclude.contains(&"read".to_string()));
    }
}
