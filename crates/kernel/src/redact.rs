//! The one secret redactor (XC-07). Every place that writes or shows diagnostic text that may
//! carry a credential (the host log writer, feedback reports, hook command summaries) calls
//! [`redact`]; there is no second word list anywhere else.

/// Replacement written in place of every secret value.
const REDACTED: &str = "[REDACTED]";

/// Token prefixes that are secrets by shape: OpenAI/Anthropic/NOEXP style `sk-` keys and GitHub
/// personal, OAuth and fine-grained tokens. Matched case-sensitively at a word start.
const TOKEN_PREFIXES: &[&str] = &["sk-", "ghp_", "gho_", "github_pat_"];
/// Shortest token body (after the prefix) treated as a secret, so prose like `sk-1` survives.
const MIN_TOKEN_BODY: usize = 6;
/// Authorization scheme prefixes whose following word is a credential (case-insensitive).
const BEARER_PREFIXES: &[&str] = &["bearer ", "bearer_"];
/// AWS access key id prefixes; followed by exactly 16 upper-case letters or digits.
const AWS_KEY_PREFIXES: &[&str] = &["AKIA", "ASIA"];
const AWS_KEY_BODY: usize = 16;
/// A `name=value` / `name: value` / `"name":"value"` pair is a secret when the lower-cased name
/// CONTAINS one of these words (`api_key`, `API_KEY_ID`, `x-api-key`, `GITHUB_TOKEN`,
/// `client_secret`, `PASSPHRASE`, `DB_PASSWORD`, `OPENAI_CREDENTIALS`, `Authorization`, ...).
const SECRET_NAME_WORDS: &[&str] = &[
    "key",
    "token",
    "secret",
    "pass",
    "pwd",
    "credential",
    "auth",
];
const PRIVATE_KEY_BEGIN: &str = "-----BEGIN ";
const PRIVATE_KEY_LABEL_END: &str = "PRIVATE KEY-----";
const PRIVATE_KEY_END: &str = "-----END ";

/// Returns `raw` with every known secret shape replaced by `[REDACTED]`: `sk-`, `ghp_`, `gho_`
/// and `github_pat_` tokens, `Bearer` credentials, AWS access key ids, PEM private key blocks,
/// and the value of any assignment whose name contains key/token/secret/pass/pwd/credential/
/// auth. Surrounding text is kept byte for byte.
pub fn redact(raw: &str) -> String {
    let s = redact_private_key_blocks(raw);
    let s = redact_prefixed_tokens(&s);
    let s = redact_aws_key_ids(&s);
    redact_secret_assignments(&s)
}

/// Redacts a log record of one or more JSON lines field by field: every JSON string value is
/// decoded, redacted with [`redact`] (or blanked whole when its key is a secret name) and
/// re-encoded, so JSON escaping (`\n`, `\t`, `\"`) can never hide a secret from the matcher.
/// Key order and every non-string byte are kept. A line that is not JSON is redacted as text.
pub fn redact_log_record(record: &str) -> String {
    let mut out = String::with_capacity(record.len());
    for line in record.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        if serde_json::from_str::<serde::de::IgnoredAny>(body).is_ok() {
            out.push_str(&redact_json_strings(body));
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

/// `json` must be one valid JSON document (checked by the caller).
fn redact_json_strings(json: &str) -> String {
    let bytes = json.as_bytes();
    let mut out = String::with_capacity(json.len());
    let (mut i, mut copied) = (0usize, 0usize);
    let mut last_key = String::new();
    let mut prev = 0u8;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            if !bytes[i].is_ascii_whitespace() {
                prev = bytes[i];
            }
            i += 1;
            continue;
        }
        let end = json_string_end(bytes, i);
        let literal = &json[i..=end];
        let is_key = bytes[end + 1..]
            .iter()
            .find(|b| !b.is_ascii_whitespace())
            .is_some_and(|b| *b == b':');
        if let Ok(decoded) = serde_json::from_str::<String>(literal) {
            if is_key {
                last_key = decoded;
            } else {
                let replacement = if prev == b':'
                    && is_secret_name(&last_key)
                    && !decoded.is_empty()
                    && !decoded.starts_with(REDACTED)
                {
                    REDACTED.to_string()
                } else {
                    redact(&decoded)
                };
                if replacement != decoded {
                    out.push_str(&json[copied..i]);
                    out.push_str(&serde_json::Value::String(replacement).to_string());
                    copied = end + 1;
                }
            }
        }
        prev = b'"';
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

fn redact_private_key_blocks(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(begin) = rest.find(PRIVATE_KEY_BEGIN) {
        let after_begin = &rest[begin + PRIVATE_KEY_BEGIN.len()..];
        let header_ok = after_begin
            .find(PRIVATE_KEY_LABEL_END)
            .is_some_and(|i| !after_begin[..i].contains('-') && i <= 32);
        if !header_ok {
            out.push_str(&rest[..begin + PRIVATE_KEY_BEGIN.len()]);
            rest = after_begin;
            continue;
        }
        out.push_str(&rest[..begin]);
        out.push_str(REDACTED);
        rest = match after_begin.find(PRIVATE_KEY_END).and_then(|end| {
            let tail = &after_begin[end..];
            tail.find(PRIVATE_KEY_LABEL_END)
                .map(|i| &tail[i + PRIVATE_KEY_LABEL_END.len()..])
        }) {
            Some(tail) => tail,
            // An unterminated block is redacted to the end: everything after BEGIN is key material.
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn redact_prefixed_tokens(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase().into_bytes();
    let mut out = String::with_capacity(input.len());
    let (mut i, mut copied) = (0usize, 0usize);
    while i < bytes.len() {
        // (prefix length, shortest body, keep the prefix word visible)
        let matched = if !at_word_start(bytes, i) {
            None
        } else if let Some(p) = TOKEN_PREFIXES
            .iter()
            .find(|p| bytes[i..].starts_with(p.as_bytes()))
        {
            Some((p.len(), MIN_TOKEN_BODY, false))
        } else {
            BEARER_PREFIXES
                .iter()
                .find(|p| lower[i..].starts_with(p.as_bytes()))
                .map(|p| (p.len(), 1, p.ends_with(' ')))
        };
        if let Some((prefix_len, min_body, keep_prefix)) = matched {
            let body_start = i + prefix_len;
            let body_len = bytes[body_start..]
                .iter()
                .take_while(|b| is_token_byte(**b))
                .count();
            if body_len >= min_body {
                // `Bearer [REDACTED]` keeps the scheme word; bare tokens are replaced whole.
                let keep_to = if keep_prefix { body_start } else { i };
                out.push_str(&input[copied..keep_to]);
                out.push_str(REDACTED);
                i = body_start + body_len;
                copied = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&input[copied..]);
    out
}

fn redact_aws_key_ids(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let (mut i, mut copied) = (0usize, 0usize);
    while i + 4 + AWS_KEY_BODY <= bytes.len() {
        let end = i + 4 + AWS_KEY_BODY;
        if at_word_start(bytes, i)
            && AWS_KEY_PREFIXES
                .iter()
                .any(|p| bytes[i..].starts_with(p.as_bytes()))
            && bytes[i + 4..end]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (end == bytes.len() || !is_word_byte(bytes[end]))
        {
            out.push_str(&input[copied..i]);
            out.push_str(REDACTED);
            i = end;
            copied = i;
            continue;
        }
        i += 1;
    }
    out.push_str(&input[copied..]);
    out
}

fn is_secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_NAME_WORDS.iter().any(|w| lower.contains(w))
}

fn redact_secret_assignments(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase().into_bytes();
    let mut out = String::with_capacity(input.len());
    let (mut i, mut copied) = (0usize, 0usize);
    while i < bytes.len() {
        if !matches!(bytes[i], b'=' | b':') {
            i += 1;
            continue;
        }
        // Name: walk back over closing quotes/escapes and spaces, then identifier bytes.
        let mut name_end = i;
        while name_end > 0 && matches!(bytes[name_end - 1], b'"' | b'\'' | b'\\' | b' ') {
            name_end -= 1;
        }
        let mut name_start = name_end;
        while name_start > 0
            && (is_word_byte(bytes[name_start - 1]) || bytes[name_start - 1] == b'-')
        {
            name_start -= 1;
        }
        if name_start == name_end || !is_secret_name(&input[name_start..name_end]) {
            i += 1;
            continue;
        }
        let mut val_start = i + 1;
        while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'"' | b'\'' | b'\\') {
            val_start += 1;
        }
        let val_len = bytes[val_start..]
            .iter()
            .take_while(|b| {
                !b.is_ascii_whitespace()
                    && !matches!(b, b'"' | b'\'' | b'\\' | b',' | b'}' | b']' | b';' | b'&')
            })
            .count();
        let value = &input[val_start..val_start + val_len];
        let leave = val_len == 0
            || value.starts_with(REDACTED)
            || matches!(value, "true" | "false" | "null")
            // `"input_tokens":120`, `token_count: 5`: a bare number after `:` is a count, not a
            // credential. After `=` (`DB_PASS=123456`) it is still redacted.
            || (bytes[i] == b':' && value.bytes().all(|b| b.is_ascii_digit()))
            // `Authorization: Bearer <credential>`: the credential is handled by the bearer rule.
            || lower[val_start..].starts_with(b"bearer ");
        if !leave {
            out.push_str(&input[copied..val_start]);
            out.push_str(REDACTED);
            copied = val_start + val_len;
        }
        i = val_start + val_len.max(1);
    }
    out.push_str(&input[copied.min(bytes.len())..]);
    out
}
