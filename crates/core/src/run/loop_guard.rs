use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use kernel::{AppError, AppResult};

pub const DEFAULT_LOOP_MAX_STEPS: u32 = 8;
pub const DEFAULT_LOOP_MAX_REPEAT_SIGNATURE: usize = 2;

/// Deterministic circuit breaker preventing runaway agentic tool loops.
/// Triggers `AppError::LoopBroken` when total tool steps exceed `max_steps` or when
/// identical `(tool_name, normalized_args)` calls exceed `max_repeat_signature`.
#[derive(Debug, Clone)]
pub struct LoopGuard {
    pub max_steps: u32,
    pub max_repeat_signature: usize,
    pub step: u32,
    pub repeat_counts: HashMap<String, usize>,
}

impl Default for LoopGuard {
    fn default() -> Self {
        Self::new(DEFAULT_LOOP_MAX_STEPS, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE)
    }
}

impl LoopGuard {
    pub fn new(max_steps: u32, max_repeat_signature: usize) -> Self {
        Self {
            max_steps: max_steps.max(1),
            max_repeat_signature: max_repeat_signature.max(1),
            step: 0,
            repeat_counts: HashMap::new(),
        }
    }

    pub fn record_step(&mut self, tool_name: &str, raw_args: &str) -> AppResult<()> {
        self.step = self.step.saturating_add(1);
        if self.step > self.max_steps {
            return Err(AppError::LoopBroken(format!(
                "Agentic tool loop exceeded max_steps ({})",
                self.max_steps
            )));
        }

        let normalized = normalize_tool_args(raw_args);
        let signature = format!("{}::{normalized}", tool_name.trim());
        let count = self.repeat_counts.entry(signature).or_insert(0);
        *count += 1;
        if *count > self.max_repeat_signature {
            return Err(AppError::LoopBroken(format!(
                "Detected repetitive tool loop for '{}' ({} identical invocations; limit {})",
                tool_name.trim(),
                *count,
                self.max_repeat_signature
            )));
        }
        Ok(())
    }
}

fn normalize_tool_args(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "{}".to_string();
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(val) => canonical_json(&val),
        Err(_) => trimmed.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            let entries: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| {
                    let key_json = serde_json::to_string(k).unwrap_or_else(|_| format!("\"{k}\""));
                    format!("{key_json}:{}", canonical_json(v))
                })
                .collect();
            format!("{{{}}}", entries.join(","))
        }
        Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(canonical_json).collect();
            format!("[{}]", items.join(","))
        }
        other => match serde_json::to_string(other) {
            Ok(serialized) => serialized,
            Err(err) => {
                tracing::warn!(
                    code = "RUN-010",
                    error = %err,
                    "Failed to canonicalize JSON primitive for loop guard"
                );
                other.to_string()
            }
        },
    }
}
