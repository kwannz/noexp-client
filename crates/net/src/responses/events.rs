//! 职责：解析 `/v1/responses` 的流式事件帧与终态 `Response`，增量组装正文、推理摘要、工具调用与用量。
//! 边界与依赖：归属 `crates/net/src/responses`，仅依赖 `kernel`、`serde`/`serde_json` 与 `crate::protocol`。
//! 核心不变量/约束：增量与终态文本必须满足前缀一致；重复或残缺工具调用严格拒绝；事件进展与实际输出分别计数，接受事件不等同输出。

use std::collections::BTreeMap;

use kernel::{
    AppError, ErrorClass, GatewayReportedUsage, StreamAttemptError, StreamAttemptOutput,
    ToolCallRequest,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::protocol::{gateway_response_error, AttemptFailure};

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Event {
    #[serde(
        rename = "response.created",
        alias = "response.in_progress",
        alias = "response.queued"
    )]
    Accepted,
    #[serde(
        rename = "response.output_text.delta",
        alias = "response.refusal.delta"
    )]
    TextDelta {
        output_index: u32,
        content_index: u32,
        delta: String,
    },
    #[serde(rename = "response.output_text.done", alias = "response.refusal.done")]
    TextDone {
        output_index: u32,
        content_index: u32,
        #[serde(alias = "refusal")]
        text: String,
    },
    #[serde(rename = "response.reasoning_summary_text.delta")]
    SummaryDelta {
        output_index: u32,
        summary_index: u32,
        delta: String,
    },
    #[serde(rename = "response.reasoning_summary_text.done")]
    SummaryDone {
        output_index: u32,
        summary_index: u32,
        text: String,
    },
    #[serde(rename = "response.function_call_arguments.delta")]
    ArgsDelta {
        output_index: u32,
        item_id: String,
        delta: String,
    },
    #[serde(rename = "response.function_call_arguments.done")]
    ArgsDone {
        output_index: u32,
        item_id: String,
        arguments: String,
    },
    #[serde(rename = "response.output_item.added")]
    ItemAdded { output_index: u32, item: Value },
    #[serde(rename = "response.output_item.done")]
    ItemDone { output_index: u32, item: Value },
    #[serde(
        rename = "response.completed",
        alias = "response.failed",
        alias = "response.incomplete"
    )]
    Terminal { response: Response },
    #[serde(rename = "error")]
    Error {
        #[serde(flatten)]
        fields: serde_json::Map<String, Value>,
    },
    #[serde(other)]
    Informational,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Item {
    Message {
        #[serde(default)]
        content: Vec<MessagePart>,
    },
    Reasoning {
        #[serde(default)]
        summary: Vec<Summary>,
    },
    FunctionCall {
        id: String,
        call_id: String,
        name: String,
        #[serde(default)]
        arguments: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum MessagePart {
    OutputText { text: String },
    Refusal { refusal: String },
}

#[derive(Deserialize)]
struct Summary {
    text: String,
}

#[derive(Deserialize)]
pub(super) struct Response {
    id: Option<String>,
    status: Status,
    #[serde(default)]
    output: Vec<Value>,
    usage: Option<Usage>,
    error: Option<Value>,
    incomplete_details: Option<Incomplete>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Completed,
    Failed,
    Incomplete,
    Cancelled,
    Queued,
    InProgress,
}

#[derive(Deserialize)]
struct Incomplete {
    reason: String,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u32>,
    output_tokens: Option<u32>,
    total_tokens: Option<u32>,
    input_tokens_details: Option<InputDetails>,
    output_tokens_details: Option<OutputDetails>,
}

#[derive(Deserialize)]
struct InputDetails {
    cached_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct OutputDetails {
    reasoning_tokens: Option<u32>,
}

#[derive(Default)]
struct Function {
    item_id: String,
    call_id: String,
    name: String,
    arguments: String,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Part {
    Text,
    Summary,
}

#[derive(Default)]
pub(super) struct Accumulator<'a> {
    on_accepted: Option<&'a (dyn Fn() -> kernel::AppResult<()> + Send + Sync)>,
    pub(super) accepted: bool,
    pub(super) progress: u64,
    pub(super) output_progress: u64,
    completed: bool,
    pub(super) response_id: Option<String>,
    pub(super) previous_missing: bool,
    done_items: BTreeMap<u32, Value>,
    content: String,
    reasoning: String,
    pieces: BTreeMap<(u32, u32, Part), String>,
    calls: BTreeMap<u32, Function>,
    usage: GatewayReportedUsage,
    replay: Vec<Value>,
    output_limited: bool,
}

pub(super) type OnDelta<'a> = &'a (dyn Fn(&str, &str) + Send + Sync);

impl<'a> Accumulator<'a> {
    pub(super) fn new(
        on_accepted: Option<&'a (dyn Fn() -> kernel::AppResult<()> + Send + Sync)>,
    ) -> Self {
        Self {
            on_accepted,
            ..Self::default()
        }
    }

    fn accept(&mut self) -> Result<(), StreamAttemptError> {
        self.accepted = true;
        if let Some(receipt) = self.on_accepted.take() {
            if let Err(error) = receipt() {
                return Err(StreamAttemptError {
                    error,
                    retryable: false,
                    upstream_response_class: None,
                    retry_after: None,
                    partial_content: self.content.clone(),
                    partial_reasoning: self.reasoning.clone(),
                });
            }
        }
        Ok(())
    }

    pub(super) fn error(&self, message: impl Into<String>) -> StreamAttemptError {
        StreamAttemptError {
            error: AppError::Gateway(message.into()),
            retryable: false,
            upstream_response_class: Some(ErrorClass::Transient),
            retry_after: None,
            partial_reasoning: self.reasoning.clone(),
            partial_content: self.content.clone(),
        }
    }

    pub(super) fn invalid_event(&self, cause: serde_json::Error) -> StreamAttemptError {
        let mut error = self.error("Invalid Responses data");
        error.error = AppError::bug(
            "NET-020",
            format!("Invalid Responses data: {cause}"),
            file!(),
            line!(),
        );
        error.upstream_response_class = Some(ErrorClass::Bug);
        error
    }
    pub(super) fn transport_error(&self, message: &str) -> StreamAttemptError {
        let mut error = self.error(message);
        error.upstream_response_class = None;
        error
    }
    fn gateway_error(&self, envelope: Value) -> AttemptFailure {
        match gateway_response_error(&envelope, &self.content, &self.reasoning) {
            Some(error) => error,
            None => AttemptFailure::from(
                self.error("Gateway sent a Responses error without a readable reason"),
            ),
        }
    }

    fn piece(
        &mut self,
        index: u32,
        part_index: u32,
        part: Part,
        value: &str,
        full: bool,
        emit: OnDelta<'_>,
    ) -> Result<(), StreamAttemptError> {
        let prior = self.pieces.entry((index, part_index, part)).or_default();
        let suffix = if full {
            let Some(suffix) = value.strip_prefix(prior.as_str()) else {
                return Err(self.error("Gateway sent inconsistent final Responses content"));
            };
            suffix
        } else {
            value
        };
        if suffix.is_empty() {
            return Ok(());
        }
        prior.push_str(suffix);
        self.output_progress = self.output_progress.saturating_add(1);
        match part {
            Part::Text => {
                self.content.push_str(suffix);
                emit("", suffix);
            }
            Part::Summary => {
                self.reasoning.push_str(suffix);
                emit(suffix, "");
            }
        }
        Ok(())
    }

    fn function(
        &mut self,
        index: u32,
        item_id: String,
    ) -> Result<&mut Function, StreamAttemptError> {
        if item_id.is_empty()
            || self
                .calls
                .get(&index)
                .is_some_and(|call| call.item_id != item_id)
        {
            return Err(self.error("Inconsistent function item identifier from Responses"));
        }
        self.output_progress = self.output_progress.saturating_add(1);
        Ok(self.calls.entry(index).or_insert_with(|| Function {
            item_id,
            ..Function::default()
        }))
    }

    fn item(
        &mut self,
        index: u32,
        raw: &Value,
        done: bool,
        emit: OnDelta<'_>,
    ) -> Result<(), StreamAttemptError> {
        let item = Item::deserialize(raw)
            .map_err(|error| self.error(format!("Invalid Responses output item: {error}")))?;
        match item {
            Item::Message { content } => {
                if done {
                    for (position, part) in content.iter().enumerate() {
                        let text = match part {
                            MessagePart::OutputText { text } => text,
                            MessagePart::Refusal { refusal } => refusal,
                        };
                        self.piece(index, position as u32, Part::Text, text, true, emit)?;
                    }
                }
            }
            Item::Reasoning { summary } => {
                if done {
                    for (position, entry) in summary.iter().enumerate() {
                        self.piece(
                            index,
                            position as u32,
                            Part::Summary,
                            &entry.text,
                            true,
                            emit,
                        )?;
                    }
                }
            }
            Item::FunctionCall {
                id,
                call_id,
                name,
                arguments,
            } => {
                let function = self.function(index, id)?;
                if call_id.is_empty()
                    || name.is_empty()
                    || (!function.call_id.is_empty() && function.call_id != call_id)
                    || (!function.name.is_empty() && function.name != name)
                    || (done && !arguments.starts_with(&function.arguments))
                {
                    return Err(self.error("Inconsistent final function call from Responses"));
                }
                function.call_id = call_id;
                function.name = name;
                if done || !arguments.is_empty() {
                    function.arguments = arguments;
                }
            }
        }
        Ok(())
    }

    pub(super) fn event(&mut self, data: &[u8], emit: OnDelta<'_>) -> Result<bool, AttemptFailure> {
        let event: Event =
            serde_json::from_slice(data).map_err(|error| self.invalid_event(error))?;
        if !matches!(event, Event::Informational) {
            self.progress = self.progress.saturating_add(1);
        }
        match event {
            Event::Accepted => self.accept()?,
            Event::TextDelta {
                output_index,
                content_index,
                delta,
            } => {
                self.accept()?;
                self.piece(output_index, content_index, Part::Text, &delta, false, emit)?;
            }
            Event::TextDone {
                output_index,
                content_index,
                text,
            } => {
                self.accept()?;
                self.piece(output_index, content_index, Part::Text, &text, true, emit)?;
            }
            Event::SummaryDelta {
                output_index,
                summary_index,
                delta,
            } => {
                self.accept()?;
                self.piece(
                    output_index,
                    summary_index,
                    Part::Summary,
                    &delta,
                    false,
                    emit,
                )?;
            }
            Event::SummaryDone {
                output_index,
                summary_index,
                text,
            } => {
                self.accept()?;
                self.piece(
                    output_index,
                    summary_index,
                    Part::Summary,
                    &text,
                    true,
                    emit,
                )?;
            }
            Event::ArgsDelta {
                output_index,
                item_id,
                delta,
            } => {
                self.accept()?;
                self.function(output_index, item_id)?
                    .arguments
                    .push_str(&delta);
            }
            Event::ArgsDone {
                output_index,
                item_id,
                arguments,
            } => {
                self.accept()?;
                let function = self.function(output_index, item_id)?;
                if !arguments.starts_with(&function.arguments) {
                    return Err(self
                        .error("Gateway sent inconsistent final function arguments")
                        .into());
                }
                function.arguments = arguments;
            }
            Event::ItemAdded { output_index, item } => {
                self.accept()?;
                self.item(output_index, &item, false, emit)?;
            }
            Event::ItemDone { output_index, item } => {
                self.accept()?;
                self.item(output_index, &item, true, emit)?;
                self.done_items.insert(output_index, item);
            }
            Event::Terminal { response } => self.terminal(response, emit)?,
            Event::Error { mut fields } => {
                self.previous_missing = !self.accepted
                    && (fields.get("error").and_then(|error| error.get("code"))
                        == Some(&Value::String("previous_response_not_found".into()))
                        || fields.get("code")
                            == Some(&Value::String("previous_response_not_found".into())));
                fields.insert("type".into(), Value::String("error".into()));
                return Err(self.gateway_error(Value::Object(fields)));
            }
            Event::Informational => {}
        }
        Ok(self.completed)
    }

    pub(super) fn terminal(
        &mut self,
        mut response: Response,
        emit: OnDelta<'_>,
    ) -> Result<(), AttemptFailure> {
        if let Some(error) = response.error {
            return Err(self.gateway_error(json!({"error":error})));
        }
        match response.status {
            Status::Completed => self.accept()?,
            Status::Incomplete
                if self.calls.is_empty()
                    && response
                        .incomplete_details
                        .as_ref()
                        .map(|d| d.reason.as_str())
                        == Some("max_output_tokens") =>
            {
                // OUT-CONT-01: a text reply cut off by the output limit is kept and continued.
                self.output_limited = true;
                self.accept()?;
            }
            Status::Incomplete => {
                let reason = response.incomplete_details.map(|details| details.reason);
                return Err(self
                    .error(match reason {
                        Some(reason) => format!("Responses generation ended incomplete: {reason}"),
                        None => "Responses generation ended incomplete".into(),
                    })
                    .into());
            }
            Status::Failed => return Err(self.error("Responses generation failed").into()),
            Status::Cancelled => {
                return Err(self
                    .error("Gateway cancelled the Responses generation")
                    .into())
            }
            Status::Queued | Status::InProgress => {
                return Err(self
                    .error("Gateway returned a nonterminal Responses status")
                    .into())
            }
        }
        if response.output.is_empty() && !self.done_items.is_empty() {
            response.output = std::mem::take(&mut self.done_items).into_values().collect();
        }
        self.response_id = response.id;
        for (index, item) in response.output.iter().enumerate() {
            self.item(index as u32, item, true, emit)?;
        }
        let mut unique = std::collections::BTreeSet::new();
        for call in self.calls.values() {
            if call.call_id.is_empty()
                || call.name.is_empty()
                || !unique.insert(call.call_id.as_str())
            {
                return Err(self
                    .error("Responses completed with an unresolved or duplicate function call")
                    .into());
            }
            serde_json::from_str::<serde_json::Map<String, Value>>(&call.arguments)
                .map_err(|_| self.error("Responses completed with invalid function arguments"))?;
        }
        if let Some(usage) = response.usage {
            self.usage = GatewayReportedUsage {
                prompt_tokens: usage.input_tokens,
                completion_tokens: usage.output_tokens,
                total_tokens: usage.total_tokens,
                cached_tokens: usage.input_tokens_details.and_then(|d| d.cached_tokens),
                reasoning_tokens: usage.output_tokens_details.and_then(|d| d.reasoning_tokens),
            };
        }
        self.completed = true;
        self.replay = response.output;
        Ok(())
    }

    pub(super) fn finish(self, cancelled: bool) -> Result<StreamAttemptOutput, StreamAttemptError> {
        if !cancelled && !self.completed {
            return Err(
                self.error("Gateway closed the Responses stream before a terminal response")
            );
        }
        let tool_calls = if cancelled {
            Vec::new()
        } else {
            self.calls
                .into_values()
                .map(|call| ToolCallRequest {
                    id: call.call_id,
                    name: call.name,
                    arguments: call.arguments,
                })
                .collect()
        };
        Ok(StreamAttemptOutput {
            content: self.content,
            reasoning: self.reasoning,
            tool_calls,
            reported_usage: self.usage,
            request_usages: vec![self.usage],
            responses_output: self.replay,
            cancelled,
            output_limited: self.output_limited,
            context_overflow: false,
            prompt_cache_key: kernel::PromptCacheKey::NotSent,
        })
    }
}
