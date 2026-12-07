//! 职责：构建与校验 `/v1/responses` 请求载荷、白名单与敏感凭据脱敏辅助原语（HTTP、WS 与本地环回代理共用）。
//! 边界与依赖：仅依赖 `kernel` 请求/凭据契约与 `serde`/`serde_json`，零 `axum`/`store` 依赖。
//! 核心不变量/约束：`store` 恒为 `false`；`prompt_cache_key` 截断至 64 字符；常量时间令牌比对与按长度降序密钥脱敏严格完备。
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (`prompt_cache_key` and its 64-character clamp follow `buildParams` in
//! `packages/ai/src/api/openai-responses.ts` and `packages/ai/src/api/openai-prompt-cache.ts`.)

use kernel::pi::GatewayCredentials;
use kernel::{ModelStreamRequest, ReasoningEffort};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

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

#[derive(Deserialize)]
struct IncomingResponsesBody {
    model: Option<String>,
    instructions: Option<String>,
    input: Option<Value>,
    tools: Option<Value>,
    reasoning: Option<Value>,
    reasoning_effort: Option<String>,
    prompt_cache_key: Option<String>,
    stream: Option<bool>,
}

pub(crate) struct ParsedResponsesRequest {
    pub(crate) model: String,
    pub(crate) instructions: String,
    pub(crate) input: Vec<Value>,
    pub(crate) tools: Vec<Value>,
    pub(crate) declared_tools: Vec<String>,
    pub(crate) reasoning_effort: ReasoningEffort,
    pub(crate) prompt_cache_key: Option<String>,
    pub(crate) stream: bool,
}

fn is_valid_model_id(m: &str) -> bool {
    let b = m.as_bytes();
    matches!(b.first(), Some(c) if c.is_ascii_alphanumeric())
        && b.len() <= 128
        && !m.contains("..")
        && !m.contains("//")
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || b"._:/-".contains(c))
}

fn is_valid_tool_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 128
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

fn extract_tool_name(tool: &Value) -> Option<String> {
    tool.get("name")
        .or_else(|| tool.pointer("/function/name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn parse_effort(raw: Option<&str>) -> ReasoningEffort {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("minimal" | "low") => ReasoningEffort::Low,
        Some("medium") => ReasoningEffort::Medium,
        Some("high") => ReasoningEffort::High,
        Some("xhigh") => ReasoningEffort::XHigh,
        Some("max") => ReasoningEffort::Max,
        _ => ReasoningEffort::Default,
    }
}

pub(crate) fn validate_model_and_tools(
    raw_model: Option<&str>,
    raw_tools: Option<Value>,
    slot_declared: &[String],
    allowed_models: &[String],
) -> Result<(String, Vec<Value>, Vec<String>), &'static str> {
    let model = raw_model
        .map(str::trim)
        .filter(|m| is_valid_model_id(m))
        .ok_or("Valid 'model' identifier required")?
        .to_owned();
    if !allowed_models.is_empty() && !allowed_models.iter().any(|m| m == &model) {
        return Err("Model is not permitted by run allowlist");
    }
    let (tools, declared_tools) = match raw_tools {
        Some(Value::Array(arr)) => {
            let mut names = Vec::with_capacity(arr.len());
            for item in &arr {
                let name = extract_tool_name(item)
                    .filter(|n| is_valid_tool_name(n))
                    .ok_or("Every tool entry must declare a valid name")?;
                if !slot_declared.is_empty() && !slot_declared.iter().any(|a| a == &name) {
                    return Err("Undeclared tool rejected by run allowlist");
                }
                names.push(name);
            }
            (arr, names)
        }
        Some(Value::Null) | None => (Vec::new(), slot_declared.to_vec()),
        Some(_) => return Err("Field 'tools' must be an array"),
    };
    Ok((model, tools, declared_tools))
}

#[allow(clippy::redundant_closure)]
pub(crate) fn parse_responses_payload(
    raw: &[u8],
    slot_declared: &[String],
    allowed_models: &[String],
    fallback_cache_key: Option<&str>,
) -> Result<ParsedResponsesRequest, &'static str> {
    let body: IncomingResponsesBody =
        serde_json::from_slice(raw).map_err(|_| "Invalid /v1/responses JSON body")?;
    let (model, tools, declared_tools) = validate_model_and_tools(
        body.model.as_deref(),
        body.tools,
        slot_declared,
        allowed_models,
    )?;
    let input = match body.input {
        Some(Value::Array(items)) => items,
        Some(Value::String(text)) => {
            vec![json!({ "role": "user", "content": [{ "type": "input_text", "text": text }] })]
        }
        _ => return Err("Field 'input' must be an array or string"),
    };
    let effort = body.reasoning.as_ref().and_then(|r| r["effort"].as_str());
    let reasoning_effort = parse_effort(effort.or(body.reasoning_effort.as_deref()));
    let prompt_cache_key = body
        .prompt_cache_key
        .and_then(|s| (!s.trim().is_empty()).then(|| s.trim().to_owned()))
        .or_else(|| fallback_cache_key.map(str::to_owned));
    Ok(ParsedResponsesRequest {
        model,
        instructions: body.instructions.unwrap_or_else(|| String::new()),
        input,
        tools,
        declared_tools,
        reasoning_effort,
        prompt_cache_key,
        stream: body.stream.unwrap_or(true),
    })
}

pub(crate) fn constant_time_eq(lhs: &[u8], rhs: &[u8]) -> bool {
    let mut diff = lhs.len() ^ rhs.len();
    for idx in 0..lhs.len().max(rhs.len()) {
        let a = lhs.get(idx).copied().unwrap_or(0);
        let b = rhs.get(idx).copied().unwrap_or(0);
        diff |= usize::from(a ^ b);
    }
    std::hint::black_box(diff) == 0
}

pub(crate) fn collect_secret_material(creds: &GatewayCredentials, run_token: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in std::iter::once(creds.api_key.expose())
        .chain(creds.extra_headers.iter().map(|(_, v)| v.as_str()))
        .chain(std::iter::once(run_token))
    {
        for s in [raw, raw.trim()] {
            if !s.is_empty() {
                out.push(s.to_owned());
            }
        }
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.len()));
    out.dedup();
    out
}

pub(crate) fn scrub_secrets(input: &str, secrets: &[&str]) -> String {
    let patterns: Vec<_> = secrets.iter().copied().filter(|s| !s.is_empty()).collect();
    if patterns.is_empty() {
        return input.to_owned();
    }
    let matcher = match aho_corasick::AhoCorasick::new(patterns) {
        Ok(matcher) => matcher,
        Err(_) => {
            tracing::warn!(
                code = "NET-001",
                reason = "redaction_pattern_capacity",
                "Diagnostic withheld because secret matching could not be prepared"
            );
            return "[REDACTED]".into();
        }
    };
    // Standard matches arrive by end offset. Coalesce backwards until no older
    // interval overlaps: each interval is pushed/popped at most once, with no sort.
    let mut spans: Vec<std::ops::Range<usize>> = Vec::new();
    for found in matcher.find_overlapping_iter(input) {
        let mut span = found.start()..found.end();
        while spans
            .last()
            .is_some_and(|previous| previous.end > span.start)
        {
            span.start = span
                .start
                .min(spans.pop().expect("last interval exists").start);
        }
        spans.push(span);
    }
    let mut out = String::with_capacity(input.len());
    let mut copied = 0;
    for span in spans {
        out.push_str(&input[copied..span.start]);
        out.push_str("[REDACTED]");
        copied = span.end;
    }
    out.push_str(&input[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_secret_scrubbing_and_allowlist_properties_hold() {
        let token = "noexp_rt_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert!(constant_time_eq(token.as_bytes(), token.as_bytes()));
        for idx in 0..token.len() {
            let mut m = token.as_bytes().to_vec();
            m[idx] ^= 0x01;
            assert!(!constant_time_eq(token.as_bytes(), &m));
        }
        let creds = GatewayCredentials {
            base_url: kernel::DEFAULT_GATEWAY_URL.to_owned(),
            api_key: kernel::Secret::new("sk-noexp-super-secret-long"),
            transport: kernel::GatewayTransport::Http,
            extra_headers: vec![("x-k".into(), "sk-noexp-super".into())],
        };
        let secrets = collect_secret_material(&creds, token);
        let refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let scrubbed = scrub_secrets(
            &format!("Echo sk-noexp-super-secret-long {token} sk-noexp-super!"),
            &refs,
        );
        assert_eq!(scrubbed, "Echo [REDACTED] [REDACTED] [REDACTED]!");
        let decl_s = ["read".to_owned(), "bash".to_owned()];
        let allow_s = ["gpt-6.1-terra".to_owned()];
        for m in ["gpt-6.1-terra", "opus-4", "../x", "-x", "a b", ""] {
            for t in ["read", "bash", "mcp__srv__op", "bad tool", "../x", ""] {
                for decl in [&[][..], &decl_s[..]] {
                    for allow_m in [&[][..], &allow_s[..]] {
                        let got = validate_model_and_tools(
                            Some(m),
                            Some(json!([{"type": "function", "name": t}])),
                            decl,
                            allow_m,
                        );
                        let exp = is_valid_model_id(m)
                            && (allow_m.is_empty() || m == "gpt-6.1-terra")
                            && is_valid_tool_name(t)
                            && (decl.is_empty() || t == "read" || t == "bash");
                        assert_eq!(got.is_ok(), exp, "m={m:?} t={t:?}");
                    }
                }
            }
        }
    }
}
