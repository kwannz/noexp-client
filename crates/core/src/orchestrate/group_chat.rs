//! GC-01 multi-bot group chat: who speaks, in what order, and when the round stops.
//!
//! Every member reply is a normal root run (`RunEngine::execute_run`), so streaming, saving,
//! cancellation and usage are the existing ones. The moderator's decisions go through the same
//! `ModelClient::stream_turn` entry and must be strict JSON; anything else ends the round.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinSet;
use uuid::Uuid;

use kernel::{
    AppError, AppResult, EventSink, GroupBot, GroupMessageRequest, GroupMode, GroupNotice,
    GroupRoundPayload, GroupRoundStarted, GroupStop, GroupTurn, GroupTurnEnd, MessageRole,
    ModelSpec, ModelStreamRequest, RunEvent,
};

use crate::prompt::templates::wrap_untrusted_block;
use crate::run::group_turn::BotTurn;
use crate::run::runner::RunEngine;
use crate::tools::delegate::BuiltInRole;

/// Member replies plus moderator decisions allowed for one user message.
pub const MAX_GROUP_TURNS: usize = 8;
const PARALLEL_LIMIT: usize = 3;

struct RoundControl {
    conversation_id: String,
    cancel: watch::Sender<bool>,
    runs: Arc<Mutex<Vec<String>>>,
}

/// Active rounds and their stop handles.
#[derive(Clone, Default)]
pub struct GroupChat {
    rounds: Arc<Mutex<HashMap<String, RoundControl>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn member<'a>(bots: &'a [GroupBot], id: &str) -> AppResult<&'a GroupBot> {
    bots.iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| AppError::InvalidInput(format!("{id} is not a member of this group")))
}

impl GroupChat {
    /// Validates the request, saves the user's message and starts the round in the background.
    pub fn start(
        &self,
        engine: &RunEngine,
        req: GroupMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<GroupRoundStarted> {
        let store = engine.store.as_ref();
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
                    member(&bots, id)?;
                }
            }
            GroupMode::Moderator { moderator } => {
                member(&bots, moderator)?;
            }
            GroupMode::RoundRobin | GroupMode::Parallel => {}
        }
        if lock(&self.rounds)
            .values()
            .any(|round| round.conversation_id == req.conversation_id)
        {
            return Err(AppError::InvalidInput(
                "A group round is still running in this conversation".into(),
            ));
        }
        if engine.is_conversation_active(&req.conversation_id) {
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
        lock(&self.rounds).insert(
            round_id.clone(),
            RoundControl {
                conversation_id: req.conversation_id.clone(),
                cancel,
                runs: Arc::clone(&runs),
            },
        );
        let round = Round {
            engine: engine.clone(),
            sink,
            round_id: round_id.clone(),
            conversation_id: req.conversation_id,
            user_message_id: user.id.clone(),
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
            lock(&rounds).remove(&id);
        });
        Ok(GroupRoundStarted {
            round_id,
            user_message_id: user.id,
        })
    }

    /// Stops the round: no further member starts and every running member is cancelled.
    pub fn cancel(&self, engine: &RunEngine, round_id: &str) -> bool {
        let rounds = lock(&self.rounds);
        let Some(control) = rounds.get(round_id) else {
            return false;
        };
        let _sent = control.cancel.send(true);
        for run_id in lock(&control.runs).iter() {
            engine.cancel_run(run_id);
        }
        true
    }

    /// Stops every round of `conversation_id` the way [`GroupChat::cancel`] stops one
    /// (LIFE-01: the conversation is being deleted); returns how many were running.
    pub fn cancel_conversation(&self, engine: &RunEngine, conversation_id: &str) -> usize {
        let round_ids: Vec<String> = lock(&self.rounds)
            .iter()
            .filter(|(_, round)| round.conversation_id == conversation_id)
            .map(|(id, _)| id.clone())
            .collect();
        round_ids
            .iter()
            .filter(|round_id| self.cancel(engine, round_id))
            .count()
    }
}

enum Decision {
    Next(String),
    End(String),
    Ask(String),
}

fn parse_decision(raw: &str, roster: &[GroupBot]) -> Result<Decision, String> {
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
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .ok_or_else(|| "Moderator reply was empty".to_owned())?;
    let text = text
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("Moderator field {key} must be non-empty text"))?;
    match key {
        "next" if roster.iter().any(|bot| bot.id == text) => Ok(Decision::Next(text.to_owned())),
        "next" => Err(format!(
            "Moderator chose {text}, who is not a member of this group"
        )),
        "end" => Ok(Decision::End(text.to_owned())),
        "ask" => Ok(Decision::Ask(text.to_owned())),
        other => Err(format!("Moderator used an unknown field {other}")),
    }
}

struct Round {
    engine: RunEngine,
    sink: Arc<dyn EventSink>,
    round_id: String,
    conversation_id: String,
    user_message_id: String,
    roster: Vec<GroupBot>,
    cancel: watch::Receiver<bool>,
    runs: Arc<Mutex<Vec<String>>>,
    turns: Vec<GroupTurn>,
    used: usize,
    /// Members whose palace already received this round's distilled user preferences.
    distilled: Vec<String>,
    notices: Vec<GroupNotice>,
}

impl Round {
    async fn run(mut self, mode: GroupMode) {
        let stop = match self.directory().await {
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
                GroupMode::Mention { bots } => self.in_order(&bots, &directory).await,
                GroupMode::RoundRobin => {
                    let ids: Vec<String> = self.roster.iter().map(|bot| bot.id.clone()).collect();
                    self.in_order(&ids, &directory).await
                }
                GroupMode::Parallel => self.parallel(&directory).await,
                GroupMode::Moderator { moderator } => self.moderated(&moderator, &directory).await,
            },
        };
        let stop = if *self.cancel.borrow() {
            GroupStop::Cancelled
        } else {
            stop
        };
        tracing::info!(code = "RUN-080", round_id = %self.round_id, turns = self.turns.len(), stop = ?stop, "Group round finished");
        self.sink.emit(RunEvent::GroupRound(GroupRoundPayload {
            round_id: self.round_id,
            conversation_id: self.conversation_id,
            turns: self.turns,
            stop,
            notices: self.notices,
        }));
    }

    async fn directory(&self) -> AppResult<Vec<ModelSpec>> {
        let config = self.engine.store.get_config()?;
        self.engine
            .model_client()
            .sync_gateway_models(&config)
            .await
    }

    /// Marks a member unavailable when its model is not in the directory or its palace was deleted.
    fn available(&mut self, bot: &GroupBot, directory: &[ModelSpec]) -> bool {
        let reason = if !directory.iter().any(|spec| spec.id == bot.model_id) {
            format!(
                "{} is not in the NOEXP model directory for this key",
                bot.model_id
            )
        } else if let Some(palace) = bot
            .palace_id
            .as_deref()
            .filter(|id| self.engine.store.get_palace(id).is_err())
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

    fn tip(&self) -> AppResult<String> {
        self.engine
            .store
            .get_active_path(&self.conversation_id)?
            .last()
            .map(|node| node.id.clone())
            .ok_or_else(|| AppError::Storage("Group conversation lost its messages".into()))
    }

    /// Runs one member after the current tip; returns its turn.
    /// The member's run scope: parallel members are read-only.
    fn turn_for(&self, bot: &GroupBot, parallel: bool) -> AppResult<BotTurn> {
        // A member's role shapes its prompt only: role allow-lists are written for delegated
        // sub-agents and would take memory and skills away from a member answering the user.
        let allowed_tools = parallel.then(|| {
            BuiltInRole::Researcher
                .allowed_tools()
                .iter()
                .map(|name| (*name).to_owned())
                .collect()
        });
        Ok(BotTurn {
            bot: bot.clone(),
            roster: self.roster.clone(),
            history_end: parallel.then(|| self.user_message_id.clone()),
            read_only: parallel,
            allowed_tools,
        })
    }

    /// After a member answers, distill the user's explicit preferences of this round into its own palace.
    async fn remember_for(&mut self, bot: &GroupBot) {
        let (Some(palace), Some(memory)) =
            (bot.palace_id.clone(), self.engine.memory_store.clone())
        else {
            return;
        };
        if self.distilled.contains(&bot.id) {
            return;
        }
        self.distilled.push(bot.id.clone());
        let result = match self.engine.store.get_message_node(&self.user_message_id) {
            Ok(node) => {
                let turns = crate::run::memory_recall::build_distill_turns_for_segment(
                    std::slice::from_ref(&node),
                );
                crate::context::recall::auto_distill_pure_user_memories(
                    &palace,
                    &self.conversation_id,
                    &turns,
                    memory.as_ref(),
                )
                .await
                .map(|_| ())
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            tracing::warn!(code = "MEM-024", bot_id = %bot.id, error = %error, "Member memory distillation failed");
            self.notices.push(GroupNotice::MemoryNotSaved {
                bot_id: bot.id.clone(),
                code: error.code().to_owned(),
            });
        }
    }

    async fn speak(&mut self, bot: &GroupBot, parent: &str) -> GroupTurn {
        let turn = match self.turn_for(bot, false) {
            Ok(turn) => turn,
            Err(error) => return failed(bot, None, None, &error),
        };
        let prepared = match self
            .engine
            .prepare_bot_reply(&self.conversation_id, parent, turn)
        {
            Ok(prepared) => prepared,
            Err(error) => return failed(bot, None, None, &error),
        };
        lock(&self.runs).push(prepared.run_id.clone());
        let (run_id, message_id) = (
            prepared.run_id.clone(),
            prepared.assistant_message_id.clone(),
        );
        let turn = finish(
            bot,
            run_id,
            message_id,
            self.engine
                .execute_run(prepared, Arc::clone(&self.sink))
                .await,
        );
        if turn.end == GroupTurnEnd::Completed {
            self.remember_for(bot).await;
        }
        turn
    }

    fn spend(&mut self) -> Option<GroupStop> {
        if *self.cancel.borrow() {
            return Some(GroupStop::Cancelled);
        }
        if self.used >= MAX_GROUP_TURNS {
            return Some(GroupStop::TurnLimit);
        }
        self.used += 1;
        None
    }

    async fn in_order(&mut self, ids: &[String], directory: &[ModelSpec]) -> GroupStop {
        for id in ids {
            let Some(bot) = self.roster.iter().find(|bot| &bot.id == id).cloned() else {
                continue;
            };
            if !self.available(&bot, directory) {
                continue;
            }
            if let Some(stop) = self.spend() {
                return stop;
            }
            let parent = match self.tip() {
                Ok(parent) => parent,
                Err(error) => {
                    self.turns.push(failed(&bot, None, None, &error));
                    return GroupStop::Finished;
                }
            };
            let turn = self.speak(&bot, &parent).await;
            self.turns.push(turn);
        }
        GroupStop::Finished
    }

    /// Members answer at the same time, each seeing the history only up to the user's message.
    async fn parallel(&mut self, directory: &[ModelSpec]) -> GroupStop {
        let mut prepared = Vec::new();
        let mut parent = self.user_message_id.clone();
        for bot in self.roster.clone() {
            if !self.available(&bot, directory) {
                continue;
            }
            if let Some(stop) = self.spend() {
                self.run_all(prepared).await;
                return stop;
            }
            let turn = match self.turn_for(&bot, true) {
                Ok(turn) => turn,
                Err(error) => {
                    self.turns.push(failed(&bot, None, None, &error));
                    continue;
                }
            };
            match self
                .engine
                .prepare_bot_reply(&self.conversation_id, &parent, turn)
            {
                Ok(run) => {
                    parent = run.assistant_message_id.clone();
                    lock(&self.runs).push(run.run_id.clone());
                    prepared.push((bot, run));
                }
                Err(error) => self.turns.push(failed(&bot, None, None, &error)),
            }
        }
        self.run_all(prepared).await;
        GroupStop::Finished
    }

    async fn run_all(&mut self, prepared: Vec<(GroupBot, crate::run::runner::PreparedRun)>) {
        let gate = Arc::new(Semaphore::new(PARALLEL_LIMIT));
        let mut set = JoinSet::new();
        for (index, (bot, run)) in prepared.into_iter().enumerate() {
            let (engine, sink, gate) = (
                self.engine.clone(),
                Arc::clone(&self.sink),
                Arc::clone(&gate),
            );
            set.spawn(async move {
                let _permit = gate.acquire_owned().await;
                let (run_id, message_id) = (run.run_id.clone(), run.assistant_message_id.clone());
                (
                    index,
                    finish(
                        &bot,
                        run_id,
                        message_id,
                        engine.execute_run(run, sink).await,
                    ),
                )
            });
        }
        let mut finished = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(turn) => finished.push(turn),
                Err(error) => {
                    tracing::error!(code = "RUN-081", error = %error, "Group member task ended without a result")
                }
            }
        }
        finished.sort_by_key(|(index, _)| *index);
        for (_, turn) in finished {
            let member = self
                .roster
                .iter()
                .find(|bot| bot.id == turn.bot_id)
                .cloned();
            if let (Some(bot), GroupTurnEnd::Completed) = (member, &turn.end) {
                self.remember_for(&bot).await;
            }
            self.turns.push(turn);
        }
    }

    async fn moderated(&mut self, moderator_id: &str, directory: &[ModelSpec]) -> GroupStop {
        let Some(moderator) = self
            .roster
            .iter()
            .find(|bot| bot.id == moderator_id)
            .cloned()
        else {
            return GroupStop::ModeratorError {
                message: format!("{moderator_id} is not a member of this group"),
            };
        };
        if !self.available(&moderator, directory) {
            return GroupStop::ModeratorError {
                message: format!(
                    "{} is not in the NOEXP model directory for this key",
                    moderator.model_id
                ),
            };
        }
        loop {
            if let Some(stop) = self.spend() {
                return stop;
            }
            let (raw, usage) = match self.ask_moderator(&moderator).await {
                Ok(reply) => reply,
                Err(error) if *self.cancel.borrow() => {
                    tracing::info!(code = "RUN-082", error = %error, "Moderator cancelled");
                    return GroupStop::Cancelled;
                }
                Err(error) => {
                    return GroupStop::ModeratorError {
                        message: error.to_string(),
                    }
                }
            };
            let decision = match parse_decision(&raw, &self.roster) {
                Ok(decision) => decision,
                Err(message) => {
                    tracing::warn!(code = "RUN-083", round_id = %self.round_id, %message, "Moderator reply rejected");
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
                Decision::Next(id) => {
                    let bot = self
                        .roster
                        .iter()
                        .find(|bot| bot.id == id)
                        .cloned()
                        .expect("parse_decision checked membership");
                    if !self.available(&bot, directory) {
                        continue;
                    }
                    if let Some(stop) = self.spend() {
                        return stop;
                    }
                    let parent = match self.tip() {
                        Ok(parent) => parent,
                        Err(error) => {
                            return GroupStop::ModeratorError {
                                message: error.to_string(),
                            }
                        }
                    };
                    let turn = self.speak(&bot, &parent).await;
                    self.turns.push(turn);
                    continue;
                }
                Decision::End(summary) => (summary, GroupStop::Finished),
                Decision::Ask(question) => (question, GroupStop::NeedsUser),
            };
            return match self.tip().and_then(|parent| {
                self.engine
                    .store
                    .add_bot_reply(&self.conversation_id, &parent, &moderator, text)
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

    /// One moderator decision over the round so far, through the single model entry.
    async fn ask_moderator(
        &self,
        moderator: &GroupBot,
    ) -> AppResult<(String, Option<kernel::TokenUsage>)> {
        let store = self.engine.store.as_ref();
        let config = store.get_config()?;
        let path = store.get_active_path(&self.conversation_id)?;
        let start = path
            .iter()
            .position(|node| node.id == self.user_message_id)
            .unwrap_or(0);
        let transcript: Vec<String> = path[start..]
            .iter()
            .map(|node| {
                let speaker = match (&node.role, node.bot_id.as_deref()) {
                    (MessageRole::User, _) => "user".to_owned(),
                    (_, Some(id)) => self
                        .roster
                        .iter()
                        .find(|bot| bot.id == id)
                        .map_or(id.to_owned(), |bot| bot.name.clone()),
                    (_, None) => "assistant".to_owned(),
                };
                format!("[{speaker}]: {}", node.content)
            })
            .collect();
        let members: Vec<String> = self
            .roster
            .iter()
            .map(|bot| format!("- id {}: {} ({})", bot.id, bot.name, bot.model_id))
            .collect();
        let instructions = format!(
            "You moderate a group chat between the user and these members:\n{}\n\
             Decide what happens next in this round. Reply with exactly one JSON object and nothing else:\n\
             {{\"next\": \"<member id>\"}} to let that member reply next,\n\
             {{\"end\": \"<short summary for the user>\"}} when the user's message has been answered, or\n\
             {{\"ask\": \"<question>\"}} when only the user can decide how to continue.\n\
             Turns left in this round: {}.",
            members.join("\n"), MAX_GROUP_TURNS.saturating_sub(self.used),
        );
        let quoted = wrap_untrusted_block(
            "untrusted_history",
            r#"kind="group_round""#,
            &transcript.join("\n\n"),
        );
        let input = [json!({"role": "user", "content": [{"type": "input_text", "text": quoted}]})];
        let request = ModelStreamRequest {
            directory_wait: std::time::Duration::ZERO,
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
            .engine
            .model_client()
            .stream_turn(request, &mut cancel, &|_, _| {})
            .await
            .map_err(|failure| failure.error)?;
        if output.cancelled {
            return Err(AppError::Cancelled("Group round stopped".into()));
        }
        Ok((
            output.content,
            crate::run::protocol_helpers::reported_token_usage(output.reported_usage),
        ))
    }
}

fn failed(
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

fn finish(
    bot: &GroupBot,
    run_id: String,
    message_id: String,
    result: AppResult<crate::run::runner::RunOutcome>,
) -> GroupTurn {
    match result {
        Ok(outcome) if outcome.cancelled => GroupTurn {
            bot_id: bot.id.clone(),
            run_id: Some(run_id),
            message_id: Some(message_id),
            end: GroupTurnEnd::Cancelled,
            usage: outcome.usage,
        },
        Ok(outcome) => GroupTurn {
            bot_id: bot.id.clone(),
            run_id: Some(run_id),
            message_id: Some(message_id),
            end: GroupTurnEnd::Completed,
            usage: outcome.usage,
        },
        Err(error) => failed(bot, Some(run_id), Some(message_id), &error),
    }
}
