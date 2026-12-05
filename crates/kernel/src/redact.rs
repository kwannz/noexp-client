//! 职责：全局唯一敏感凭据脱敏器（`XC-07`）及其零堆分配字节级有界判定核心（`redact_core`）。
//! 边界与依赖：归属 `crates/kernel`，仅依赖标准库与 `serde_json`，供宿主日志、反馈报告与命令摘要统一调用。
//! 核心不变量/约束：前缀令牌（含 `\n`/`\t`/`\uXXXX` JSON 转义边界）、PEM 私钥块（含未闭合块）、AWS 密钥与敏感键值赋值零明文泄漏。

#![allow(unexpected_cfgs)]

use std::borrow::Cow;

const REDACTED: &str = "[REDACTED]";
const TOKEN_PREFIXES: &[&str] = &["sk-", "ghp_", "gho_", "github_pat_"];
const MIN_TOKEN_BODY: usize = 6;
const BEARER_PREFIXES: &[&str] = &["bearer ", "bearer_"];
const AWS_KEY_PREFIXES: &[&str] = &["AKIA", "ASIA"];
const AWS_KEY_BODY: usize = 16;
/// Whole segments (split on `_`, `-`, `.`, spaces and camelCase humps) that mark a key as secret.
const SECRET_NAME_SEGMENTS: &[&str] = &[
    "key",
    "keys",
    "apikey",
    "secret",
    "secrets",
    "pass",
    "passwd",
    "password",
    "passphrase",
    "pwd",
    "credential",
    "credentials",
    "creds",
    "auth",
    "authorization",
];
/// Substrings that make a run-together segment (`DBPASSWORD`, `OPENAIAPIKEY`) secret.
const SECRET_NAME_INFIXES: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "secret",
    "apikey",
    "credential",
    "privatekey",
    "accesskey",
    "authtoken",
    "accesstoken",
    "refreshtoken",
    "apitoken",
    "bearertoken",
];
/// Usage prefixes (`input_tokens`, `MAXTOKENS`) that count model tokens rather than credentials.
const TOKEN_USAGE_WORDS: &[&str] = &[
    "input",
    "output",
    "total",
    "max",
    "min",
    "cached",
    "prompt",
    "completion",
    "reasoning",
    "used",
    "remaining",
    "limit",
    "budget",
];
/// Trailing measure segments (`token_count`, `key_size`, `tokens_len`) exempt from secret matching.
const MEASURE_NAME_SEGMENTS: &[&str] =
    &["count", "counts", "len", "length", "size", "limit", "total"];
/// `Authorization` schemes whose scheme word stays visible while the credential is redacted.
const AUTH_SCHEMES: &[&str] = &[
    "basic",
    "bearer",
    "token",
    "digest",
    "negotiate",
    "ntlm",
    "apikey",
    "dpop",
    "hoba",
    "mutual",
];
const PRIVATE_KEY_BEGIN: &str = "-----BEGIN ";
const PRIVATE_KEY_LABEL_END: &str = "PRIVATE KEY-----";
const PRIVATE_KEY_END: &str = "-----END ";

/// Replaces every recognised secret token, PEM private key block, AWS key id, and secret assignment with `[REDACTED]`.
pub fn redact(raw: &str) -> String {
    let tokens = redact_token_spans(raw);
    match redact_secret_assignments(&tokens) {
        Cow::Borrowed(_) => tokens.into_owned(),
        Cow::Owned(out) => out,
    }
}

/// Redacts JSONL log records field-by-field (decoding string escapes before matching) and plain lines as text.
pub fn redact_log_record(record: &str) -> String {
    let mut out = String::with_capacity(record.len());
    for line in record.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        if serde_json::from_str::<serde::de::IgnoredAny>(body).is_ok() {
            out.push_str(&redact_json_values(body));
        } else {
            out.push_str(&redact(body));
        }
        out.push_str(&line[body.len()..]);
    }
    out
}

/// Index of the closing quote of the JSON string literal that opens at `start`.
fn json_string_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() && bytes[i] != b'"' {
        i += if bytes[i] == b'\\' { 2 } else { 1 };
    }
    i.min(bytes.len() - 1)
}

/// Exclusive end of the JSON value that starts at `start` in a valid JSON document.
fn json_value_end(bytes: &[u8], start: usize) -> usize {
    match bytes[start] {
        b'"' => json_string_end(bytes, start) + 1,
        b'[' | b'{' => {
            let (mut i, mut depth) = (start, 0usize);
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => i = json_string_end(bytes, i),
                    b'[' | b'{' => depth += 1,
                    b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            return i + 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            bytes.len()
        }
        _ => {
            start
                + bytes[start..]
                    .iter()
                    .take_while(|b| !b.is_ascii_whitespace() && !matches!(b, b',' | b']' | b'}'))
                    .count()
        }
    }
}

fn skip_json_whitespace(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// `json` must be one valid JSON document (checked by the caller).
fn redact_json_values(json: &str) -> String {
    let bytes = json.as_bytes();
    let redacted_literal = serde_json::Value::String(REDACTED.to_string()).to_string();
    let mut out = String::with_capacity(json.len());
    let (mut i, mut copied) = (0usize, 0usize);
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let end = json_string_end(bytes, i);
        let literal = &json[i..=end];
        let after = skip_json_whitespace(bytes, end + 1);
        let is_key = bytes.get(after) == Some(&b':');
        let Ok(decoded) = serde_json::from_str::<String>(literal) else {
            i = end + 1;
            continue;
        };
        if is_key {
            i = end + 1;
            if is_secret_name(&decoded) {
                let value_start = skip_json_whitespace(bytes, after + 1);
                let value_end = json_value_end(bytes, value_start);
                let value = &json[value_start..value_end];
                if !matches!(value, "null" | "\"\"") && value != redacted_literal {
                    out.push_str(&json[copied..value_start]);
                    out.push_str(&redacted_literal);
                    copied = value_end;
                }
                i = value_end;
            }
            continue;
        }
        let replacement = redact(&decoded);
        if replacement != decoded {
            out.push_str(&json[copied..i]);
            out.push_str(&serde_json::Value::String(replacement).to_string());
            copied = end + 1;
        }
        i = end + 1;
    }
    out.push_str(&json[copied..]);
    out
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=' | b'~')
}

/// True when an odd number of backslashes ends right before `pos`, i.e. the byte at `pos` is
/// escaped.
fn escaped_at(bytes: &[u8], pos: usize) -> bool {
    bytes[..pos]
        .iter()
        .rev()
        .take_while(|b| **b == b'\\')
        .count()
        % 2
        == 1
}

/// A token can start at `pos` when the byte before it is not a word byte, or when the bytes
/// before it are an escape sequence (`\n`, `\t`, `\r`, `\b`, `\f`, `\uXXXX`): JSON and debug
/// output spell a newline or tab that way, and the escape letter must not hide the token.
fn at_word_start(bytes: &[u8], pos: usize) -> bool {
    if pos == 0 || !is_word_byte(bytes[pos - 1]) {
        return true;
    }
    let short_escape =
        matches!(bytes[pos - 1], b'n' | b't' | b'r' | b'b' | b'f') && escaped_at(bytes, pos - 1);
    let unicode_escape = pos >= 6
        && bytes[pos - 5] == b'u'
        && bytes[pos - 4..pos].iter().all(u8::is_ascii_hexdigit)
        && escaped_at(bytes, pos - 5);
    short_escape || unicode_escape
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Pure zero-allocation PEM block classifier starting at `begin` (where `PRIVATE_KEY_BEGIN`
/// matched): returns `Ok(end)` of the secret span (to `bytes.len()` when unterminated) or `Err(next)`
/// when the header label is not a valid PEM private key banner.
pub(crate) fn classify_private_key_block_end(bytes: &[u8], begin: usize) -> Result<usize, usize> {
    let after_idx = begin + PRIVATE_KEY_BEGIN.len();
    let after_begin = &bytes[after_idx..];
    let label_end = PRIVATE_KEY_LABEL_END.as_bytes();
    let header_ok = find_subslice(after_begin, label_end)
        .is_some_and(|i| !after_begin[..i].contains(&b'-') && i <= 32);
    if !header_ok {
        return Err(after_idx);
    }
    let end_idx = find_subslice(after_begin, PRIVATE_KEY_END.as_bytes())
        .and_then(|end| {
            let tail = &after_begin[end..];
            find_subslice(tail, label_end).map(|i| after_idx + end + i + label_end.len())
        })
        .unwrap_or(bytes.len());
    Ok(end_idx)
}

/// Pure zero-allocation prefixed-token / Bearer classifier at byte index `pos`: returns
/// `(replace_start, replace_end)` when a secret starts at `pos`.
pub(crate) fn classify_prefixed_token_span(bytes: &[u8], pos: usize) -> Option<(usize, usize)> {
    if pos >= bytes.len() || !at_word_start(bytes, pos) {
        return None;
    }
    let tail = &bytes[pos..];
    let matched = if let Some(p) = TOKEN_PREFIXES
        .iter()
        .find(|p| tail.starts_with(p.as_bytes()))
    {
        Some((p.len(), MIN_TOKEN_BODY, false))
    } else {
        BEARER_PREFIXES.iter().find_map(|p| {
            let pb = p.as_bytes();
            (tail.len() >= pb.len() && tail[..pb.len()].eq_ignore_ascii_case(pb)).then_some((
                pb.len(),
                1,
                p.ends_with(' '),
            ))
        })
    }?;
    let (prefix_len, min_body, keep_prefix) = matched;
    let body_start = pos + prefix_len;
    let body_len = bytes[body_start..]
        .iter()
        .take_while(|b| is_token_byte(**b))
        .count();
    (body_len >= min_body).then_some((
        if keep_prefix { body_start } else { pos },
        body_start + body_len,
    ))
}

/// Pure zero-allocation AWS access-key classifier at byte index `pos`.
pub(crate) fn classify_aws_key_span(bytes: &[u8], pos: usize) -> Option<(usize, usize)> {
    let end = pos.checked_add(4 + AWS_KEY_BODY)?;
    (end <= bytes.len()
        && at_word_start(bytes, pos)
        && AWS_KEY_PREFIXES
            .iter()
            .any(|p| bytes[pos..].starts_with(p.as_bytes()))
        && bytes[pos + 4..end]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && (end == bytes.len() || !is_word_byte(bytes[end])))
    .then_some((pos, end))
}

fn redact_token_spans(input: &str) -> Cow<'_, str> {
    let bytes = input.as_bytes();
    let mut out = String::new();
    let (mut i, mut copied) = (0usize, 0usize);
    while i < bytes.len() {
        let span = match bytes[i] {
            b'-' if bytes[i..].starts_with(PRIVATE_KEY_BEGIN.as_bytes()) => {
                classify_private_key_block_end(bytes, i)
                    .ok()
                    .map(|end| (i, end))
            }
            b's' | b'g' | b'b' | b'B' => classify_prefixed_token_span(bytes, i),
            b'A' => classify_aws_key_span(bytes, i),
            _ => None,
        };
        if let Some((keep_to, mut end)) = span {
            // A prefixed token can consume the beginning of a PEM header. Include
            // the overlapping private-key block before advancing past that token.
            let lookahead = end
                .saturating_add(PRIVATE_KEY_BEGIN.len() - 1)
                .min(bytes.len());
            if let Some(offset) = find_subslice(&bytes[i..lookahead], PRIVATE_KEY_BEGIN.as_bytes())
            {
                if let Ok(pem_end) = classify_private_key_block_end(bytes, i + offset) {
                    end = end.max(pem_end);
                }
            }
            if copied == 0 {
                out.reserve(input.len());
            }
            out.push_str(&input[copied..keep_to]);
            out.push_str(REDACTED);
            (i, copied) = (end, end);
        } else {
            i += 1;
        }
    }
    if copied == 0 {
        Cow::Borrowed(input)
    } else {
        out.push_str(&input[copied..]);
        Cow::Owned(out)
    }
}

/// Lower-cased segments of `name`, split on `_`, `-`, `.`, spaces and camelCase humps
/// (`accessToken` -> access, token; `APIKey` -> api, key).
fn name_segments(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut segments = Vec::new();
    let mut current = String::new();
    for (idx, &c) in chars.iter().enumerate() {
        if matches!(c, '_' | '-' | '.' | ' ') {
            segments.push(std::mem::take(&mut current));
            continue;
        }
        let prev = idx.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(idx + 1);
        let hump = c.is_ascii_uppercase()
            && prev.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase() && next.is_some_and(char::is_ascii_lowercase))
            });
        if hump {
            segments.push(std::mem::take(&mut current));
        }
        current.push(c.to_ascii_lowercase());
    }
    segments.push(current);
    segments.retain(|s| !s.is_empty());
    segments
}

/// The segment at `idx` is `token`/`tokens`, or ends with them as one run-together word
/// (`GITHUBTOKEN`, `MAXTOKENS`). Returns `Some(true)` when it counts model tokens rather than
/// holding one: preceded by a usage word (`input_tokens`, or `MAXTOKENS` as one segment) or
/// followed by a measure word (`tokens_len`). `None` when the segment is not about tokens.
fn is_usage_token(segments: &[String], idx: usize) -> Option<bool> {
    let seg = segments[idx].as_str();
    let stem = seg
        .strip_suffix("tokens")
        .or_else(|| seg.strip_suffix("token"))?;
    let usage = if stem.is_empty() {
        idx.checked_sub(1)
            .is_some_and(|p| TOKEN_USAGE_WORDS.contains(&segments[p].as_str()))
    } else {
        TOKEN_USAGE_WORDS.contains(&stem)
    };
    let measured = segments
        .get(idx + 1)
        .is_some_and(|n| MEASURE_NAME_SEGMENTS.contains(&n.as_str()));
    Some(usage || measured)
}

/// True when `name` (a JSON key or the name before `=`/`:` in text) names a secret: one of its
/// segments is in [`SECRET_NAME_SEGMENTS`], contains a word from [`SECRET_NAME_INFIXES`], or
/// is (or ends with) `token`/`tokens` outside usage counts (see [`is_usage_token`]). A name
/// whose last segment is a measure word is never a secret.
fn is_secret_name(name: &str) -> bool {
    let segments = name_segments(name);
    let measures = segments
        .last()
        .is_some_and(|last| MEASURE_NAME_SEGMENTS.contains(&last.as_str()));
    !measures
        && (0..segments.len()).any(|idx| {
            let s = segments[idx].as_str();
            SECRET_NAME_SEGMENTS.contains(&s)
                || SECRET_NAME_INFIXES.iter().any(|w| s.contains(w))
                || is_usage_token(&segments, idx) == Some(false)
        })
}

/// Length of the unquoted value run starting at `from`: up to whitespace or a delimiter.
fn unquoted_run(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .take_while(|b| {
            !b.is_ascii_whitespace()
                && !matches!(b, b'"' | b'\'' | b'\\' | b',' | b'}' | b']' | b';' | b'&')
        })
        .count()
}

/// When `name` is an authorization header and `value` starts with a known scheme word and a
/// space (`Basic FAKE…`), the length of that `scheme ` prefix, which stays visible.
fn known_scheme_prefix(name: &str, value: &str) -> Option<usize> {
    if !name.to_ascii_lowercase().contains("authoriz") {
        return None;
    }
    let (scheme, _) = value.split_once(' ')?;
    AUTH_SCHEMES
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
        .then_some(scheme.len() + 1)
}

/// Byte range of the secret value that follows the separator at `sep`, or `None` when there is
/// nothing to redact. A quoted value (`"…"`, `'…'`, `\"…\"`) is taken whole up to its closing
/// quote, spaces included; an `Authorization` value keeps a known scheme word and loses the
/// credential, and after an unknown scheme the whole rest of the header value is redacted,
/// scheme word included.
fn secret_value_span(input: &str, sep: usize, name: &str) -> Option<std::ops::Range<usize>> {
    let bytes = input.as_bytes();
    let mut p = sep + 1;
    while p < bytes.len() && bytes[p] == b' ' {
        p += 1;
    }
    let rest = &bytes[p..];
    let quote = if rest.starts_with(b"\\\"") || rest.starts_with(b"\\'") {
        Some(&rest[..2])
    } else if matches!(rest.first(), Some(b'"' | b'\'')) {
        Some(&rest[..1])
    } else {
        None
    };
    let (start, end) = if let Some(quote) = quote {
        let start = p + quote.len();
        let line_end = input[start..].find('\n').map_or(bytes.len(), |n| start + n);
        let mut end = start;
        while end < line_end && !bytes[end..].starts_with(quote) {
            // Inside a single-character quote, a backslash escapes the next byte.
            end += if quote.len() == 1 && bytes[end] == b'\\' {
                2
            } else {
                1
            };
        }
        (start, end.min(line_end))
    } else {
        let end = p + unquoted_run(bytes, p);
        let value = &input[p..end];
        if matches!(value, "true" | "false" | "null") {
            return None;
        }
        let is_authorization = name.to_ascii_lowercase().contains("authoriz");
        if is_authorization && known_scheme_prefix(name, &input[p..]).is_none() {
            // A scheme we do not know: we cannot tell where its credential ends, so the whole
            // rest of the header value (to the line end or a closing quote/escape) goes.
            let rest = &input[p..];
            let stop = rest
                .find(['\n', '\r', '"', '\'', '\\'])
                .unwrap_or(rest.len());
            let end = p + rest[..stop].trim_end().len();
            return (end > p && &input[p..end] != REDACTED).then_some(p..end);
        }
        // `Authorization: <scheme> <credential>`: extend over the credential word (which an
        // earlier pass may already have replaced, as with `Bearer [REDACTED]`).
        let cred = end + 1;
        let cred_len = if bytes.get(end) != Some(&b' ') {
            0
        } else if input[cred..].starts_with(REDACTED) {
            REDACTED.len()
        } else {
            unquoted_run(bytes, cred)
        };
        if is_authorization && cred_len > 0 {
            (p, cred + cred_len)
        } else {
            (p, end)
        }
    };
    let start = start + known_scheme_prefix(name, &input[start..end]).unwrap_or(0);
    let value = &input[start..end];
    (!value.is_empty() && !value.starts_with(REDACTED)).then_some(start..end)
}

fn redact_secret_assignments(input: &str) -> Cow<'_, str> {
    let bytes = input.as_bytes();
    let mut out = String::new();
    let (mut i, mut copied) = (0usize, 0usize);
    while i < bytes.len() {
        if !matches!(bytes[i], b'=' | b':') {
            i += 1;
            continue;
        }
        // Name: walk back over closing quotes/escapes and spaces, then identifier bytes,
        // dots included (`client.secret.id`), so every segment of a dotted name is seen.
        let mut name_end = i;
        while name_end > 0 && matches!(bytes[name_end - 1], b'"' | b'\'' | b'\\' | b' ') {
            name_end -= 1;
        }
        let mut name_start = name_end;
        while name_start > 0
            && (is_word_byte(bytes[name_start - 1]) || matches!(bytes[name_start - 1], b'-' | b'.'))
        {
            name_start -= 1;
        }
        let name = &input[name_start..name_end];
        let span = (!name.is_empty() && is_secret_name(name))
            .then(|| secret_value_span(input, i, name))
            .flatten();
        let Some(span) = span else {
            i += 1;
            continue;
        };
        if copied == 0 {
            out.reserve(input.len());
        }
        out.push_str(&input[copied..span.start]);
        out.push_str(REDACTED);
        copied = span.end;
        i = span.end.max(i + 1);
    }
    if copied == 0 {
        Cow::Borrowed(input)
    } else {
        out.push_str(&input[copied..]);
        Cow::Owned(out)
    }
}

#[cfg(test)]
#[path = "redact_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "redact_formal_tests.rs"]
mod formal_kani;
