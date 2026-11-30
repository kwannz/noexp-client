use std::time::Instant;

const OPEN_THINK_TAG: &str = "<think>";
const CLOSE_THINK_TAG: &str = "</think>";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ParsedChunk {
    pub reasoning: String,
    pub content: String,
}

/// Incremental state-machine parser separating chain-of-thought reasoning from user-facing
/// output across arbitrary SSE chunk boundaries. Supports both inline `<think>...</think>`
/// tags and explicit provider reasoning fields (`reasoning_content` / `thinking_delta`).
#[derive(Debug, Default, Clone)]
pub struct ThinkStreamParser {
    in_think: bool,
    pending: String,
}

impl ThinkStreamParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_reasoning(&mut self, text: &str) -> ParsedChunk {
        ParsedChunk {
            reasoning: text.to_string(),
            content: String::new(),
        }
    }

    pub fn push_content(&mut self, chunk: &str) -> ParsedChunk {
        let mut out = ParsedChunk::default();
        if chunk.is_empty() {
            return out;
        }
        self.pending.push_str(chunk);

        loop {
            let target = if self.in_think {
                CLOSE_THINK_TAG
            } else {
                OPEN_THINK_TAG
            };

            if let Some(idx) = self.pending.find(target) {
                let before = &self.pending[..idx];
                if self.in_think {
                    out.reasoning.push_str(before);
                } else {
                    out.content.push_str(before);
                }
                self.pending.drain(..idx + target.len());
                self.in_think = !self.in_think;
                continue;
            }

            let keep_len = longest_tag_prefix_suffix(&self.pending, target);
            let flush_len = self.pending.len().saturating_sub(keep_len);
            if flush_len > 0 {
                let safe_slice = &self.pending[..flush_len];
                if self.in_think {
                    out.reasoning.push_str(safe_slice);
                } else {
                    out.content.push_str(safe_slice);
                }
                self.pending.drain(..flush_len);
            }
            break;
        }

        out
    }

    pub fn finish(&mut self) -> ParsedChunk {
        let mut out = ParsedChunk::default();
        if !self.pending.is_empty() {
            if self.in_think {
                out.reasoning.push_str(&self.pending);
            } else {
                out.content.push_str(&self.pending);
            }
            self.pending.clear();
        }
        out
    }
}

/// Returns the byte length of the longest proper prefix of `tag` that matches the tail of `buf`.
/// Because `tag` is pure ASCII, any matched length is guaranteed to be a valid UTF-8 boundary.
fn longest_tag_prefix_suffix(buf: &str, tag: &str) -> usize {
    let max_len = (tag.len().saturating_sub(1)).min(buf.len());
    for len in (1..=max_len).rev() {
        if buf.ends_with(&tag[..len]) {
            return len;
        }
    }
    0
}

#[derive(Debug, Default)]
pub(crate) struct ReasoningTimer {
    started_at: Option<Instant>,
    duration_ms: Option<u64>,
}

impl ReasoningTimer {
    pub(crate) fn on_reasoning_delta(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
        self.duration_ms = None;
    }

    pub(crate) fn on_content_or_tool_after_reasoning(&mut self) {
        if let Some(start) = self.started_at {
            if self.duration_ms.is_none() {
                let elapsed = start.elapsed().as_millis().max(1) as u64;
                self.duration_ms = Some(elapsed);
            }
        }
    }

    pub(crate) fn finish(&mut self) -> Option<u64> {
        if let Some(ms) = self.duration_ms {
            return Some(ms);
        }
        self.started_at
            .map(|start| start.elapsed().as_millis().max(1) as u64)
    }
}

pub(crate) fn combine_turn_text(acc: &str, extra: &str) -> String {
    if acc.is_empty() {
        extra.to_string()
    } else if extra.is_empty() {
        acc.to_string()
    } else {
        format!("{acc}{extra}")
    }
}
