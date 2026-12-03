//! 职责：构建发往网关 `/v1/responses` 的请求载荷（HTTP 与 WebSocket 共用）。
//! 边界与依赖：仅依赖 `kernel` 请求契约与 `serde`，供 `crates/net/src/responses/` 子模块使用。
//! 核心不变量/约束：`store` 恒为 `false`；`prompt_cache_key` 严格截断至 64 字符且在网关拒收后省略。
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (`prompt_cache_key` and its 64-character clamp follow `buildParams` in
//! `packages/ai/src/api/openai-responses.ts` and `packages/ai/src/api/openai-prompt-cache.ts`.)

use kernel::{ModelStreamRequest, ReasoningEffort};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
pub(super) struct CreateResponse {
    pub(super) model: String,
    store: bool,
    include: [&'static str; 1],
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) instructions: String,
    pub input: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) tools: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Reasoning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) previous_response_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) prompt_cache_key: Option<String>,
}

#[derive(Serialize)]
struct Reasoning {
    effort: ReasoningEffort,
}

/// pi `OPENAI_PROMPT_CACHE_KEY_MAX_LENGTH`: OpenAI refuses a longer `prompt_cache_key`.
const PROMPT_CACHE_KEY_MAX_CHARS: usize = 64;

/// pi `clampOpenAIPromptCacheKey`: the key cut to its first 64 characters.
fn clamp_prompt_cache_key(key: &str) -> String {
    key.chars().take(PROMPT_CACHE_KEY_MAX_CHARS).collect()
}

impl CreateResponse {
    /// The request body; `send_cache_key` is false once the gateway has refused the key.
    pub(super) fn new(request: &ModelStreamRequest<'_>, send_cache_key: bool) -> Self {
        Self {
            prompt_cache_key: request
                .prompt_cache_key
                .filter(|_| send_cache_key)
                .map(clamp_prompt_cache_key),
            model: request.model.to_owned(),
            store: false,
            include: ["reasoning.encrypted_content"],
            previous_response_id: None,
            instructions: request.instructions.to_owned(),
            input: request.input.to_vec(),
            tools: request.tools.to_vec(),
            reasoning: request.reasoning_effort.is_thinking().then_some(Reasoning {
                effort: request.reasoning_effort,
            }),
        }
    }
}
