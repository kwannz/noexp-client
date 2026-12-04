//! 职责：在 `PiRuntime` 上实现 GC-01 多 Bot 群聊（`RoundRobin`、`Mention`、`Parallel`、`Moderator`），为每个成员维护独立 `pi` 会话与隔离记忆宫殿。
//! 边界与依赖：位于 `crates/app/src/pi`，复用 `PiRuntime::run_group_member_turn`、`core::context::recall`、`ModelClient` 与 `store::SqliteStore`。
//! 核心不变量/约束：成员从不递归 `delegate`；其他成员发言一律经 `<untrusted_history>` 隔离；`Parallel` 模式强制只读工具集与 `Plan` 权限。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core::context::recall::{auto_distill_pure_user_memories, DistillableTurn};
use kernel::pi::PiBuiltinTool;
use kernel::{
    AppError, AppResult, EventSink, GroupBot, GroupMessageRequest, GroupMode, GroupNotice,
    GroupRoundPayload, GroupRoundStarted, GroupStop, GroupTurn, GroupTurnEnd, MemoryStore,
    MessageNode, MessageRole, ModelSpec, ModelStreamRequest, PermissionMode, RunEvent, Store,
    TokenUsage,
};
use serde_json::{json, Value};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::bridge::bridged_tool_names;
use super::fanout::resolve_active_workspace_path;
use super::runtime::{GroupMemberTurnSpec, PiRuntime};
use super::side_chat::write_bot_session_history;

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

fn lock_map<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn find_member<'a>(bots: &'a [GroupBot], id: &str) -> AppResult<&'a GroupBot> {
    bots.iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| AppError::InvalidInput(format!("{id} is not a member of this group")))
}

impl PiGroupController {
    pub(crate) fn has_active_round(&self, conversation_id: &str) -> bool {
        lock_map(&self.rounds)
            .values()
            .any(|round| round.conversation_id == conversation_id)
    }

    pub(crate) fn start(
        &self,
        runtime: &PiRuntime,
        req: GroupMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<GroupRoundStarted> {
        let store = runtime.store();
        if req.content.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Message content must be provided".into(),
            ));
        }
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
            }
            GroupMode::RoundRobin | GroupMode::Parallel => {}
        }
        if self.has_active_round(&req.conversation_id) {
            return Err(AppError::InvalidInput(
                "A group round is still running in this conversation".into(),
            ));
        }
        if runtime.is_conversation_active(&req.conversation_id) {
            return Err(AppError::InvalidInput(
                "A reply is still running in this conversation".into(),
            ));
        }
        let parent = store
            .get_active_path(&req.conversation_id)?
            .last()
            .map(|node| node.id.clone());
        let user = store.add_message_branch(
            &req.conversation_id,
            parent,
            MessageRole::User,
            None,
            req.content.clone(),
            None,
            Vec::new(),
            None,
        )?;
        let round_id = Uuid::new_v4().to_string();
        let (cancel, cancel_rx) = watch::channel(false);
        let runs = Arc::new(Mutex::new(Vec::new()));
        lock_map(&self.rounds).insert(
            round_id.clone(),
            RoundControl {
                conversation_id: req.conversation_id.clone(),
                cancel,
                runs: Arc::clone(&runs),
            },
        );
        let round = GroupRoundRunner {
            runtime: runtime.clone(),
            sink,
            round_id: round_id.clone(),
            conversation_id: req.conversation_id,
            user_message_id: user.id.clone(),
            user_question: req.content,
            roster: bots,
            cancel: cancel_rx,
            runs,
            turns: Vec::new(),
            used: 0,
            distilled: Vec::new(),
            notices: Vec::new(),
        };
        let rounds = Arc::clone(&self.rounds);
        tokio::spawn(async move {
            let id = round.round_id.clone();
            round.run(req.mode).await;
            lock_map(&rounds).remove(&id);
        });
        Ok(GroupRoundStarted {
            round_id,
            user_message_id: user.id,
        })
    }

    pub(crate) fn cancel(&self, runtime: &PiRuntime, round_id: &str) -> bool {
        let rounds = lock_map(&self.rounds);
        let Some(control) = rounds.get(round_id) else {
            return false;
        };
        let _sent = control.cancel.send(true);
        for run_id in lock_map(&control.runs).iter() {
            let _cancelled = runtime.cancel_run(run_id);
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
    let object = value
        .as_object()
        .filter(|object| object.len() == 1)
        .ok_or_else(|| {
            "Moderator reply must be one of {\"next\"}, {\"end\"} or {\"ask\"}".to_owned()
        })?;
    let (key, text) = object
        .iter()
        .next()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .ok_or_else(|| "Moderator reply was empty".to_owned())?;
    let text = text
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| format!("Moderator field {key} must be non-empty text"))?;
    match key {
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

fn wrap_untrusted_tag(tag: &str, attrs: &str, inner: &str) -> String {
    let sanitized = inner
        .replace(&format!("</{tag}>"), "[stripped-closing-tag]")
        .replace(&format!("<{tag}"), "[stripped-opening-tag");
    format!("<{tag} {attrs}>\n{sanitized}\n</{tag}>")
}

struct GroupRoundRunner {
    runtime: PiRuntime,
    sink: Arc<dyn EventSink>,
    round_id: String,
    conversation_id: String,
    user_message_id: String,
    user_question: String,
    roster: Vec<GroupBot>,
    cancel: watch::Receiver<bool>,
    runs: Arc<Mutex<Vec<String>>>,
    turns: Vec<GroupTurn>,
    used: usize,
    distilled: Vec<String>,
    notices: Vec<GroupNotice>,
}

impl GroupRoundRunner {
    async fn run(mut self, mode: GroupMode) {
        let stop = match self.fetch_directory().await {
            Err(error) => {
                for bot in self.roster.clone() {
                    self.turns.push(GroupTurn {
                        bot_id: bot.id,
                        run_id: None,
                        message_id: None,
                        end: GroupTurnEnd::Unavailable {
                            reason: error.to_string(),
                        },
                        usage: None,
                    });
                }
                GroupStop::Finished
            }
            Ok(directory) => match mode {
                GroupMode::Mention { bots } => self.run_in_order(&bots, &directory).await,
                GroupMode::RoundRobin => {
                    let ids: Vec<String> = self.roster.iter().map(|bot| bot.id.clone()).collect();
                    self.run_in_order(&ids, &directory).await
                }
                GroupMode::Parallel => self.run_parallel(&directory).await,
                GroupMode::Moderator { moderator } => {
                    self.run_moderated(&moderator, &directory).await
                }
            },
        };
        let stop = if *self.cancel.borrow() {
            GroupStop::Cancelled
        } else {
            stop
        };
        tracing::info!(
            code = "PI-080",
            round_id = %self.round_id,
            turns = self.turns.len(),
            stop = ?stop,
            "Group round finished"
        );
        self.sink.emit(RunEvent::GroupRound(GroupRoundPayload {
            round_id: self.round_id,
            conversation_id: self.conversation_id,
            turns: self.turns,
            stop,
            notices: self.notices,
        }));
    }

    async fn fetch_directory(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.runtime.store().get_config()?;
        self.runtime
            .model_client()
            .sync_gateway_models(&config)
            .await
    }

    fn check_available(&mut self, bot: &GroupBot, directory: &[ModelSpec]) -> bool {
        let reason = if !directory.iter().any(|spec| spec.id == bot.model_id) {
            format!(
                "{} is not in the NOEXP model directory for this key",
                bot.model_id
            )
        } else if let Some(palace) = bot
            .palace_id
            .as_deref()
            .filter(|id| self.runtime.store().get_palace(id).is_err())
        {
            format!(
                "memory palace {palace} was deleted; save the members again to give this member a new one"
            )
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
        self.runtime
            .store()
            .get_active_path(&self.conversation_id)?
            .last()
            .map(|node| node.id.clone())
            .ok_or_else(|| AppError::Storage("Group conversation lost its messages".into()))
    }

    fn spend_turn(&mut self) -> Option<GroupStop> {
        if *self.cancel.borrow() {
            return Some(GroupStop::Cancelled);
        }
        if self.used >= MAX_GROUP_TURNS {
            return Some(GroupStop::TurnLimit);
        }
        self.used += 1;
        None
    }

    async fn distill_user_memory_for(&mut self, bot: &GroupBot) {
        let Some(ref palace) = bot.palace_id else {
            return;
        };
        if self.distilled.contains(&bot.id) {
            return;
        }
        self.distilled.push(bot.id.clone());
        let tainted = super::bridge::conversation_has_untrusted_tool_history(
            self.runtime.store(),
            &self.conversation_id,
        );
        let res = match self.runtime.store().get_message_node(&self.user_message_id) {
            Ok(node) => {
                let turns = [DistillableTurn {
                    message_id: node.id,
                    role: node.role,
                    content: node.content,
                    tainted_by_untrusted: tainted,
                }];
                auto_distill_pure_user_memories(
                    palace,
                    &self.conversation_id,
                    &turns,
                    self.runtime.memory_store().as_ref() as &dyn MemoryStore,
                )
                .await
                .map(|_| ())
            }
            Err(err) => Err(err),
        };
        if let Err(error) = res {
            tracing::warn!(
                code = "PI-084",
                bot_id = %bot.id,
                error = %error,
                "Member memory distillation failed"
            );
            self.notices.push(GroupNotice::MemoryNotSaved {
                bot_id: bot.id.clone(),
                code: error.code().to_owned(),
            });
        }
    }

    async fn speak_member(&mut self, bot: &GroupBot, parent_id: &str) -> GroupTurn {
        let placeholder = match (self.runtime.store().as_ref() as &dyn Store).add_bot_reply(
            &self.conversation_id,
            parent_id,
            bot,
            String::new(),
        ) {
            Ok(node) => node,
            Err(err) => return failed_turn(bot, None, None, &err),
        };
        let run_id = Uuid::new_v4().to_string();
        lock_map(&self.runs).push(run_id.clone());
        let turn = execute_bot_turn_into_node(
            &self.runtime,
            &self.conversation_id,
            bot,
            &self.roster,
            parent_id,
            &self.user_question,
            &run_id,
            &placeholder.id,
            false,
            self.cancel.clone(),
            Arc::clone(&self.sink),
        )
        .await;
        if turn.end == GroupTurnEnd::Completed {
            self.distill_user_memory_for(bot).await;
        }
        turn
    }

    async fn run_in_order(&mut self, ids: &[String], directory: &[ModelSpec]) -> GroupStop {
        for id in ids {
            let Some(bot) = self.roster.iter().find(|b| &b.id == id).cloned() else {
                continue;
            };
            if !self.check_available(&bot, directory) {
                continue;
            }
            if let Some(stop) = self.spend_turn() {
                return stop;
            }
            let parent = match self.current_tip() {
                Ok(p) => p,
                Err(err) => {
                    self.turns.push(failed_turn(&bot, None, None, &err));
                    return GroupStop::Finished;
                }
            };
            let turn = self.speak_member(&bot, &parent).await;
            self.turns.push(turn);
        }
        GroupStop::Finished
    }

    async fn run_parallel(&mut self, directory: &[ModelSpec]) -> GroupStop {
        let mut prepared: Vec<(GroupBot, String, String)> = Vec::new();
        let mut chain_parent = self.user_message_id.clone();
        for bot in self.roster.clone() {
            if !self.check_available(&bot, directory) {
                continue;
            }
            if let Some(stop) = self.spend_turn() {
                self.execute_parallel_batch(prepared).await;
                return stop;
            }
            match (self.runtime.store().as_ref() as &dyn Store).add_bot_reply(
                &self.conversation_id,
                &chain_parent,
                &bot,
                String::new(),
            ) {
                Ok(node) => {
                    let run_id = Uuid::new_v4().to_string();
                    chain_parent = node.id.clone();
                    lock_map(&self.runs).push(run_id.clone());
                    prepared.push((bot, run_id, node.id));
                }
                Err(err) => self.turns.push(failed_turn(&bot, None, None, &err)),
            }
        }
        self.execute_parallel_batch(prepared).await;
        GroupStop::Finished
    }

    async fn execute_parallel_batch(&mut self, batch: Vec<(GroupBot, String, String)>) {
        let gate = Arc::new(Semaphore::new(PARALLEL_LIMIT));
        let mut set = JoinSet::new();
        for (idx, (bot, run_id, msg_id)) in batch.into_iter().enumerate() {
            let rt = self.runtime.clone();
            let conv_id = self.conversation_id.clone();
            let roster = self.roster.clone();
            let history_end = self.user_message_id.clone();
            let question = self.user_question.clone();
            let cancel_rx = self.cancel.clone();
            let sink = Arc::clone(&self.sink);
            let gate_c = Arc::clone(&gate);
            set.spawn(async move {
                let _permit = gate_c.acquire_owned().await;
                let turn = execute_bot_turn_into_node(
                    &rt,
                    &conv_id,
                    &bot,
                    &roster,
                    &history_end,
                    &question,
                    &run_id,
                    &msg_id,
                    true,
                    cancel_rx,
                    sink,
                )
                .await;
                (idx, turn)
            });
        }
        let mut finished = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(pair) => finished.push(pair),
                Err(err) => {
                    tracing::error!(
                        code = "PI-081",
                        error = %err,
                        "Parallel group member task ended unexpectedly"
                    );
                }
            }
        }
        finished.sort_by_key(|(idx, _)| *idx);
        for (_, turn) in finished {
            if turn.end == GroupTurnEnd::Completed {
                if let Some(bot) = self.roster.iter().find(|b| b.id == turn.bot_id).cloned() {
                    self.distill_user_memory_for(&bot).await;
                }
            }
            self.turns.push(turn);
        }
    }

    async fn run_moderated(&mut self, moderator_id: &str, directory: &[ModelSpec]) -> GroupStop {
        let Some(moderator) = self.roster.iter().find(|b| b.id == moderator_id).cloned() else {
            return GroupStop::ModeratorError {
                message: format!("{moderator_id} is not a member of this group"),
            };
        };
        if !self.check_available(&moderator, directory) {
            return GroupStop::ModeratorError {
                message: format!(
                    "{} is not in the NOEXP model directory for this key",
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
                Err(error) if *self.cancel.borrow() => {
                    tracing::info!(code = "PI-082", error = %error, "Moderator cancelled");
                    return GroupStop::Cancelled;
                }
                Err(error) => {
                    return GroupStop::ModeratorError {
                        message: error.to_string(),
                    }
                }
            };
            let decision = match parse_moderator_decision(&raw, &self.roster) {
                Ok(d) => d,
                Err(message) => {
                    tracing::warn!(
                        code = "PI-083",
                        round_id = %self.round_id,
                        %message,
                        "Moderator reply rejected"
                    );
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
                    let Some(bot) = self.roster.iter().find(|b| b.id == id).cloned() else {
                        continue;
                    };
                    if !self.check_available(&bot, directory) {
                        continue;
                    }
                    if let Some(stop) = self.spend_turn() {
                        return stop;
                    }
                    let parent = match self.current_tip() {
                        Ok(p) => p,
                        Err(err) => {
                            return GroupStop::ModeratorError {
                                message: err.to_string(),
                            }
                        }
                    };
                    let turn = self.speak_member(&bot, &parent).await;
                    self.turns.push(turn);
                    continue;
                }
                ModeratorDecision::End(summary) => (summary, GroupStop::Finished),
                ModeratorDecision::Ask(question) => (question, GroupStop::NeedsUser),
            };
            return match self.current_tip().and_then(|parent| {
                (self.runtime.store().as_ref() as &dyn Store).add_bot_reply(
                    &self.conversation_id,
                    &parent,
                    &moderator,
                    text,
                )
            }) {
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
        let store = self.runtime.store();
        let config = store.get_config()?;
        let path = store.get_active_path(&self.conversation_id)?;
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
                        .roster
                        .iter()
                        .find(|b| b.id == id)
                        .map_or(id.to_owned(), |b| b.name.clone()),
                    (_, None) => "assistant".to_owned(),
                };
                format!("[{speaker}]: {}", node.content)
            })
            .collect();
        let members: Vec<String> = self
            .roster
            .iter()
            .map(|b| format!("- id {}: {} ({})", b.id, b.name, b.model_id))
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
        let quoted = wrap_untrusted_tag(
            "untrusted_history",
            r#"kind="group_round""#,
            &transcript.join("\n\n"),
        );
        let input = [json!({"role": "user", "content": [{"type": "input_text", "text": quoted}]})];
        let request = ModelStreamRequest {
            directory_wait: Duration::ZERO,
            config: &config,
            model: &moderator.model_id,
            instructions: &instructions,
            input: input.as_slice().into(),
            tools: &[],
            reasoning_effort: moderator.reasoning_effort,
            on_accepted: None,
            on_notice: None,
            prompt_cache_key: None,
        };
        let mut cancel = self.cancel.clone();
        let output = self
            .runtime
            .model_client()
            .stream_turn(request, &mut cancel, &|_, _| {})
            .await
            .map_err(|f| f.error)?;
        if output.cancelled {
            return Err(AppError::Cancelled("Group round stopped".into()));
        }
        let usage = output.reported_usage.prompt_tokens.map(|prompt| {
            let comp = output.reported_usage.completion_tokens.unwrap_or(0);
            let total = output
                .reported_usage
                .total_tokens
                .unwrap_or_else(|| prompt.saturating_add(comp));
            TokenUsage {
                prompt_tokens: Some(prompt),
                completion_tokens: Some(comp),
                total_tokens: Some(total),
                cached_tokens: output.reported_usage.cached_tokens,
                reasoning_tokens: output.reported_usage.reasoning_tokens,
                cost_usd: None,
            }
        });
        Ok((output.content, usage))
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_bot_turn_into_node(
    runtime: &PiRuntime,
    conversation_id: &str,
    bot: &GroupBot,
    roster: &[GroupBot],
    history_end_id: &str,
    user_question: &str,
    run_id: &str,
    assistant_message_id: &str,
    read_only: bool,
    cancel_rx: watch::Receiver<bool>,
    sink: Arc<dyn EventSink>,
) -> GroupTurn {
    let store = runtime.store();
    let conv = match store.get_conversation(conversation_id) {
        Ok(c) => c,
        Err(err) => {
            return failed_turn(
                bot,
                Some(run_id.to_owned()),
                Some(assistant_message_id.to_owned()),
                &err,
            )
        }
    };
    let active_path = match store.get_active_path(conversation_id) {
        Ok(p) => p,
        Err(err) => {
            return failed_turn(
                bot,
                Some(run_id.to_owned()),
                Some(assistant_message_id.to_owned()),
                &err,
            )
        }
    };
    let end_idx = active_path
        .iter()
        .position(|n| n.id == history_end_id)
        .unwrap_or_else(|| active_path.len().saturating_sub(1));
    let slice: Vec<&MessageNode> = active_path
        .iter()
        .take(end_idx + 1)
        .filter(|n| !n.muted_from_context && n.id != assistant_message_id)
        .collect();

    let session_path = runtime
        .paths()
        .group_bot_session_path(conversation_id, &bot.id);
    let cwd = resolve_active_workspace_path(&conv)
        .unwrap_or_else(|| runtime.paths().scratch_workspace_dir.clone());
    let prompt_text =
        match write_bot_session_history(store, &session_path, &cwd, bot, roster, &slice) {
            Ok(p) => p,
            Err(err) => {
                return failed_turn(
                    bot,
                    Some(run_id.to_owned()),
                    Some(assistant_message_id.to_owned()),
                    &err,
                )
            }
        };

    let names = bridged_tool_names();
    let mut exclude_tools = vec![names.delegate.to_string()];
    if read_only {
        exclude_tools.push(PiBuiltinTool::Write.as_str().to_string());
        exclude_tools.push(PiBuiltinTool::Edit.as_str().to_string());
        exclude_tools.push(PiBuiltinTool::Bash.as_str().to_string());
        exclude_tools.push(names.remember.to_string());
        exclude_tools.push(names.computer_act.to_string());
    }

    let peer_list: Vec<String> = roster
        .iter()
        .filter(|m| m.id != bot.id)
        .map(|m| format!("{} ({})", m.name, m.model_id))
        .collect();
    let mut identity = format!(
        "You are {} ({}) participating in a multi-assistant group conversation.",
        bot.name, bot.model_id
    );
    if !peer_list.is_empty() {
        identity.push_str(&format!(" Other members: {}.", peer_list.join(", ")));
    }
    if let Some(ref role_hint) = bot.role {
        identity.push_str(&format!(" Your role perspective: {role_hint}."));
    }

    let spec = GroupMemberTurnSpec {
        run_id: run_id.to_owned(),
        conversation_id: conversation_id.to_owned(),
        assistant_message_id: assistant_message_id.to_owned(),
        bot: bot.clone(),
        session_path,
        prompt_text,
        recall_query: user_question.to_owned(),
        append_system_prompts: vec![identity],
        workspace_cwd: cwd,
        has_bound_workspace: resolve_active_workspace_path(&conv).is_some(),
        mode_override: read_only.then_some(PermissionMode::Plan),
        exclude_tools,
        cancel_rx,
    };

    match runtime.run_group_member_turn(spec, sink).await {
        Ok((cancelled, usage)) if cancelled => GroupTurn {
            bot_id: bot.id.clone(),
            run_id: Some(run_id.to_owned()),
            message_id: Some(assistant_message_id.to_owned()),
            end: GroupTurnEnd::Cancelled,
            usage,
        },
        Ok((_cancelled, usage)) => GroupTurn {
            bot_id: bot.id.clone(),
            run_id: Some(run_id.to_owned()),
            message_id: Some(assistant_message_id.to_owned()),
            end: GroupTurnEnd::Completed,
            usage,
        },
        Err(err) => failed_turn(
            bot,
            Some(run_id.to_owned()),
            Some(assistant_message_id.to_owned()),
            &err,
        ),
    }
}

fn failed_turn(
    bot: &GroupBot,
    run_id: Option<String>,
    message_id: Option<String>,
    error: &AppError,
) -> GroupTurn {
    tracing::warn!(
        code = %error.code(),
        bot_id = %bot.id,
        error = %error,
        "Group member turn failed"
    );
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
