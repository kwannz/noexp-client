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
/// A `name=value` / `name: value` / `"name":"value"` pair is a secret when one of the name's
/// segments (split on `_`, `-`, `.`, spaces and camelCase humps, lower-cased) is one of these
/// words: `api_key`, `API_KEY_ID`, `x-api-key`, `apiKey`, `GITHUB_TOKEN`, `accessToken`,
/// `client.secret.id`, `PASSPHRASE`, `DB_PASSWORD`, `OPENAI_CREDENTIALS`, `Authorization`, ...
/// Whole segments, not substrings, so `author`, `keyboard`, `bypass`, `passed` and `passive`
/// are ordinary names. `token` and `tokens` follow [`is_usage_token`].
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
/// Words that make a segment secret wherever they occur inside it, for run-together names such
/// as `DBPASSWORD`, `MYSECRET` or `OPENAIAPIKEY`. None of them is part of an ordinary word.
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
/// A `token`/`tokens` segment right after one of these counts model tokens (`input_tokens`,
/// `max_tokens`); so does a run-together segment that is one of these plus `token(s)`
/// (`MAXTOKENS`).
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
/// A name whose LAST segment is one of these measures something (`token_count`, `key_size`)
/// and is not a secret even when an earlier segment is a secret word; a `token(s)` segment
/// right before one of these (`tokens_len`) is a measure too.
const MEASURE_NAME_SEGMENTS: &[&str] =
    &["count", "counts", "len", "length", "size", "limit", "total"];
/// `Authorization` schemes whose word stays visible while the credential after it is redacted
/// (case-insensitive). Any other scheme is redacted together with its credential.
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

/// Returns `raw` with every known secret shape replaced by `[REDACTED]`: `sk-`, `ghp_`, `gho_`
/// and `github_pat_` tokens, `Bearer` credentials, AWS access key ids, PEM private key blocks,
/// and the value of any assignment whose name has a secret word as a whole segment (see
/// [`SECRET_NAME_SEGMENTS`]). Surrounding text is kept byte for byte.
pub fn redact(raw: &str) -> String {
    let s = redact_private_key_blocks(raw);
    let s = redact_prefixed_tokens(&s);
    let s = redact_aws_key_ids(&s);
    redact_secret_assignments(&s)
}

/// Redacts a log record of one or more JSON lines field by field. The whole value of a key
/// that is a secret name — string, number, boolean, array or object — is replaced by the
/// string `"[REDACTED]"` (`null` and `""` carry nothing and stay). Every other JSON string is
/// decoded, redacted with [`redact`] and re-encoded, so JSON escaping (`\n`, `\t`, `\"`) can
/// never hide a secret from the matcher. Key order and every other byte are kept. A line that
/// is not JSON is redacted as text.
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

fn redact_secret_assignments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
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
        out.push_str(&input[copied..span.start]);
        out.push_str(REDACTED);
        copied = span.end;
        i = span.end.max(i + 1);
    }
    out.push_str(&input[copied.min(bytes.len())..]);
    out
}
