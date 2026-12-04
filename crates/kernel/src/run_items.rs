//! A run's function calls and tool outputs, stored with the reply they belong to and sent again
//! in later requests (CTX-ITEMS-01, ADR-018 defect #2), as pi persists tool-call and tool-result
//! entries and opencode replays tool parts as call/result pairs.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.

use std::collections::HashMap;
#[cfg(test)]
use std::collections::HashSet;

use serde_json::{json, Value};

use crate::text::{estimate_tokens, IMAGE_ATTACHMENT_TOKENS};

/// The output sent for a call that never got one (pi `transformMessages`).
pub const NO_RESULT_PROVIDED: &str = "No result provided";

/// One Responses item a run added for a tool: the model's call or the tool's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunItem {
    FunctionCall {
        call_id: String,
        name: String,
        arguments: String,
    },
    FunctionCallOutput {
        call_id: String,
        output: String,
    },
}

impl RunItem {
    pub fn call_id(&self) -> &str {
        match self {
            Self::FunctionCall { call_id, .. } | Self::FunctionCallOutput { call_id, .. } => {
                call_id
            }
        }
    }

    /// The Responses input item. A call is sent without the gateway's item id, which is only
    /// valid for the response that produced it.
    pub fn response_item(&self) -> Value {
        match self {
            Self::FunctionCall {
                call_id,
                name,
                arguments,
            } => {
                json!({"type": "function_call", "call_id": call_id, "name": name, "arguments": arguments})
            }
            Self::FunctionCallOutput { call_id, output } => {
                json!({"type": "function_call_output", "call_id": call_id, "output": output})
            }
        }
    }

    /// Estimated tokens of the item, counted the same way as any other Responses item.
    pub fn estimated_tokens(&self) -> u32 {
        estimate_response_items_tokens(&[self.response_item()])
    }
}

/// A stored run item: the request turn of the run whose output added it, and the item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunItemRecord {
    pub turn: u32,
    pub item: RunItem,
}

/// Stored run items by the id of the reply they belong to, in the order they were added.
pub type RunItemsByMessage = HashMap<String, Vec<RunItemRecord>>;

/// The Responses items to send again for one reply's stored run items. Following pi
/// `transformMessages`, every call of a request turn that has no output gets one saying
/// [`NO_RESULT_PROVIDED`] right after that turn's outputs (a run cancelled or refused in the
/// middle of a tool batch), so the gateway never sees a call without its output. An output
/// without its call cannot be sent and is left out.
#[cfg(test)]
fn replay_run_items(records: &[RunItemRecord]) -> Vec<Value> {
    let mut replay = Vec::with_capacity(records.len());
    let mut start = 0;
    while start < records.len() {
        let turn = records[start].turn;
        let end = records[start..]
            .iter()
            .position(|record| record.turn != turn)
            .map_or(records.len(), |offset| start + offset);
        let group = &records[start..end];
        let calls: Vec<&str> = group
            .iter()
            .filter(|record| matches!(record.item, RunItem::FunctionCall { .. }))
            .map(|record| record.item.call_id())
            .collect();
        let mut answered: HashSet<&str> = HashSet::new();
        for record in group {
            let call_id = record.item.call_id();
            if matches!(record.item, RunItem::FunctionCallOutput { .. })
                && (!calls.contains(&call_id) || !answered.insert(call_id))
            {
                continue;
            }
            replay.push(record.item.response_item());
        }
        for call_id in calls {
            if !answered.contains(call_id) {
                replay.push(
                    RunItem::FunctionCallOutput {
                        call_id: call_id.to_owned(),
                        output: NO_RESULT_PROVIDED.to_owned(),
                    }
                    .response_item(),
                );
            }
        }
        start = end;
    }
    replay
}

/// The estimated tokens of Responses input items (function calls, their outputs, messages,
/// screenshots): the text of every `text`, `output`, `arguments` and `name` field and a fixed
/// amount per image.
pub fn estimate_response_items_tokens(items: &[Value]) -> u32 {
    fn walk(value: &Value) -> u32 {
        match value {
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("input_image") {
                    return IMAGE_ATTACHMENT_TOKENS;
                }
                ["text", "output", "arguments", "name"]
                    .iter()
                    .filter_map(|key| map.get(*key).and_then(Value::as_str))
                    .map(estimate_tokens)
                    .sum::<u32>()
                    .saturating_add(map.get("content").map_or(0, |content| match content {
                        Value::String(text) => estimate_tokens(text),
                        other => walk(other),
                    }))
            }
            Value::Array(entries) => entries.iter().map(walk).fold(0, u32::saturating_add),
            _ => 0,
        }
    }
    items.iter().map(walk).fold(0, u32::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(turn: u32, id: &str) -> RunItemRecord {
        RunItemRecord {
            turn,
            item: RunItem::FunctionCall {
                call_id: id.into(),
                name: "read_file".into(),
                arguments: "{}".into(),
            },
        }
    }

    fn output(turn: u32, id: &str, text: &str) -> RunItemRecord {
        RunItemRecord {
            turn,
            item: RunItem::FunctionCallOutput {
                call_id: id.into(),
                output: text.into(),
            },
        }
    }

    fn shape(items: &[Value]) -> Vec<(String, String, String)> {
        items
            .iter()
            .map(|item| {
                (
                    item["type"].as_str().unwrap_or_default().to_owned(),
                    item["call_id"].as_str().unwrap_or_default().to_owned(),
                    item["output"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn a_call_without_output_gets_no_result_provided_after_its_turn() {
        let replay = replay_run_items(&[
            call(1, "a"),
            call(1, "b"),
            output(1, "a", "done"),
            call(2, "c"),
            output(2, "c", "ok"),
            call(3, "d"),
        ]);
        let fc = || "function_call".to_owned();
        let out = || "function_call_output".to_owned();
        assert_eq!(
            shape(&replay),
            vec![
                (fc(), "a".into(), String::new()),
                (fc(), "b".into(), String::new()),
                (out(), "a".into(), "done".into()),
                (out(), "b".into(), NO_RESULT_PROVIDED.into()),
                (fc(), "c".into(), String::new()),
                (out(), "c".into(), "ok".into()),
                (fc(), "d".into(), String::new()),
                (out(), "d".into(), NO_RESULT_PROVIDED.into()),
            ]
        );
        assert!(replay[0].get("id").is_none(), "no gateway item id");
    }

    #[test]
    fn an_output_without_its_call_and_a_second_output_are_left_out() {
        let replay = replay_run_items(&[
            output(1, "lost", "orphan"),
            call(1, "a"),
            output(1, "a", "first"),
            output(1, "a", "second"),
        ]);
        assert_eq!(replay.len(), 2);
        assert_eq!(replay[1]["output"], "first");
    }

    #[test]
    fn an_item_is_estimated_like_any_other_response_item() {
        let item = RunItem::FunctionCallOutput {
            call_id: "a".into(),
            output: "x".repeat(400),
        };
        assert_eq!(
            item.estimated_tokens(),
            estimate_response_items_tokens(&[item.response_item()])
        );
        assert!(item.estimated_tokens() >= 100);
    }
}
