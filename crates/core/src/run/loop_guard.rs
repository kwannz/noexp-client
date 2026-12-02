use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use serde_json::Value;

use kernel::{AppError, AppResult};

use crate::tools::computer_tools::COMPUTER_ACT_TOOL_NAME;

/// M7: one run may deliver at most this many desktop actions.
pub const MAX_COMPUTER_ACTIONS_PER_RUN: u32 = 30;
/// M7: this many identical consecutive screenshots mean the screen stopped changing.
pub const MAX_IDENTICAL_SCREENSHOTS: u32 = 3;

pub use crate::run::limits::{
    DEFAULT_LOOP_MAX_REPEAT_SIGNATURE, DEFAULT_LOOP_MAX_STEPS, DEFAULT_RUN_MAX_DURATION,
};

/// Deterministic circuit breaker preventing runaway agentic tool loops.
/// Triggers `AppError::LoopBroken` when total tool steps exceed `max_steps`,
/// identical `(tool_name, normalized_args)` calls exceed `max_repeat_signature`,
/// or wall-clock run duration exceeds `max_duration`.
#[derive(Debug, Clone)]
pub struct LoopGuard {
    pub max_steps: u32,
    pub max_repeat_signature: usize,
    pub max_duration: Duration,
    pub started_at: Instant,
    pub step: u32,
    pub repeat_counts: HashMap<String, usize>,
    computer_actions: u32,
    last_screenshot: Option<(u64, u32)>,
}

impl Default for LoopGuard {
    fn default() -> Self {
        Self::new(DEFAULT_LOOP_MAX_STEPS, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE)
    }
}

impl LoopGuard {
    pub fn new(max_steps: u32, max_repeat_signature: usize) -> Self {
        Self::with_duration(max_steps, max_repeat_signature, DEFAULT_RUN_MAX_DURATION)
    }

    pub fn with_duration(
        max_steps: u32,
        max_repeat_signature: usize,
        max_duration: Duration,
    ) -> Self {
        Self {
            max_steps: max_steps.max(1),
            max_repeat_signature: max_repeat_signature.max(1),
            max_duration,
            started_at: Instant::now(),
            step: 0,
            repeat_counts: HashMap::new(),
            computer_actions: 0,
            last_screenshot: None,
        }
    }

    pub fn check_duration(&self) -> AppResult<()> {
        if self.started_at.elapsed() > self.max_duration {
            return Err(AppError::LoopBroken(format!(
                "Agentic run exceeded maximum duration ({}s)",
                self.max_duration.as_secs().max(1)
            )));
        }
        Ok(())
    }

    pub fn remaining_steps(&self) -> u32 {
        self.max_steps.saturating_sub(self.step).max(1)
    }

    pub fn remaining_duration(&self) -> Duration {
        self.max_duration.saturating_sub(self.started_at.elapsed())
    }

    pub fn record_step(&mut self, tool_name: &str, raw_args: &str) -> AppResult<()> {
        self.check_duration()?;
        self.step = self.step.saturating_add(1);
        if self.step > self.max_steps {
            return Err(AppError::LoopBroken(format!(
                "Agentic tool loop exceeded max_steps ({})",
                self.max_steps
            )));
        }

        if tool_name.trim() == COMPUTER_ACT_TOOL_NAME {
            self.computer_actions = self.computer_actions.saturating_add(1);
            if self.computer_actions > MAX_COMPUTER_ACTIONS_PER_RUN {
                return Err(AppError::LoopBroken(format!(
                    "Desktop control stopped: this run reached its limit of {MAX_COMPUTER_ACTIONS_PER_RUN} desktop actions"
                )));
            }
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

    /// Records a delivered desktop screenshot; the third identical one in a row stops the run.
    pub fn record_screenshot(&mut self, digest: u64) -> AppResult<()> {
        let repeats = match self.last_screenshot {
            Some((last, count)) if last == digest => count.saturating_add(1),
            _ => 1,
        };
        self.last_screenshot = Some((digest, repeats));
        if repeats >= MAX_IDENTICAL_SCREENSHOTS {
            return Err(AppError::LoopBroken(format!(
                "Desktop control stopped: the last {MAX_IDENTICAL_SCREENSHOTS} screenshots were identical, so the screen is not changing"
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
                    code = "RUN-020",
                    error = %err,
                    "Failed to canonicalize JSON primitive for loop guard"
                );
                other.to_string()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_delivers_at_most_thirty_desktop_actions() {
        let mut guard = LoopGuard::new(500, 500);
        for n in 0..MAX_COMPUTER_ACTIONS_PER_RUN {
            guard
                .record_step(COMPUTER_ACT_TOOL_NAME, &format!("{{\"n\":{n}}}"))
                .expect("within the cap");
            guard
                .record_step("computer_screenshot", &format!("{{\"n\":{n}}}"))
                .expect("screenshots are not actions");
        }
        let err = guard
            .record_step(COMPUTER_ACT_TOOL_NAME, "{\"n\":31}")
            .expect_err("31st action");
        assert!(matches!(err, AppError::LoopBroken(_)));
        assert!(err.to_string().contains("30 desktop actions"), "{err}");
    }

    #[test]
    fn three_identical_screenshots_in_a_row_stop_the_run() {
        let mut guard = LoopGuard::default();
        guard.record_screenshot(1).expect("first");
        guard.record_screenshot(1).expect("second");
        guard
            .record_screenshot(2)
            .expect("changed screen resets the count");
        guard
            .record_screenshot(2)
            .expect("second of the new screen");
        let err = guard.record_screenshot(2).expect_err("third identical");
        assert!(
            err.to_string().contains("3 screenshots were identical"),
            "{err}"
        );
    }
}
