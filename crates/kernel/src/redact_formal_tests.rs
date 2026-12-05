//! 职责：`redact` 纯同步字节核心（前缀令牌、PEM 私钥块、JSON 转义边界与 AWS 密钥）的 Kani 形式化证明与有界穷举镜像测试。
//! 边界与依赖：仅在 `#[cfg(test)]` 与 `#[cfg(kani)]` 下作为 `kernel::redact` 子模块编译，零外部 I/O、零 `HashMap`。
//! 核心不变量/约束：奇数反斜杠 JSON 短转义或 `\uXXXX` 后紧跟的秘密前缀必 100% 覆盖秘密主体字节；未闭合 PEM 块脱敏至末尾。

#![allow(unexpected_cfgs)]

use crate::redact::*;

#[derive(Clone, Copy)]
enum EscapeBoundary {
    Empty,
    Space,
    Quote,
    WordChar(u8),
    ShortEscape { slashes: u8, code: u8 },
    UnicodeEscape { slashes: u8, hex: [u8; 4] },
}

fn write_boundary(buf: &mut [u8], boundary: EscapeBoundary) -> (usize, bool) {
    match boundary {
        EscapeBoundary::Empty => (0, true),
        EscapeBoundary::Space => {
            buf[0] = b' ';
            (1, true)
        }
        EscapeBoundary::Quote => {
            buf[0] = b'"';
            (1, true)
        }
        EscapeBoundary::WordChar(ch) => {
            buf[0] = ch;
            (1, false)
        }
        EscapeBoundary::ShortEscape { slashes, code } => {
            let n = usize::from(slashes);
            let mut idx = 0;
            while idx < n {
                buf[idx] = b'\\';
                idx += 1;
            }
            buf[n] = code;
            let odd = n % 2 == 1;
            let is_esc_code = matches!(code, b'n' | b't' | b'r' | b'b' | b'f');
            let starts_word = !is_word_byte(code) || (odd && is_esc_code);
            (n + 1, starts_word)
        }
        EscapeBoundary::UnicodeEscape { slashes, hex } => {
            let n = usize::from(slashes);
            let mut idx = 0;
            while idx < n {
                buf[idx] = b'\\';
                idx += 1;
            }
            buf[n] = b'u';
            buf[n + 1] = hex[0];
            buf[n + 2] = hex[1];
            buf[n + 3] = hex[2];
            buf[n + 4] = hex[3];
            let odd = n % 2 == 1;
            let all_hex = hex.iter().all(u8::is_ascii_hexdigit);
            let last_is_word = is_word_byte(hex[3]);
            let starts_word = !last_is_word || (odd && all_hex);
            (n + 5, starts_word)
        }
    }
}

fn verify_prefix_and_escape_invariant(
    boundary: EscapeBoundary,
    prefix_kind: u8,
    body_bytes: [u8; 8],
    body_len: usize,
    suffix: u8,
) {
    let (prefix_bytes, min_body, keep_prefix): (&[u8], usize, bool) = match prefix_kind % 6 {
        0 => (b"sk-", MIN_TOKEN_BODY, false),
        1 => (b"ghp_", MIN_TOKEN_BODY, false),
        2 => (b"gho_", MIN_TOKEN_BODY, false),
        3 => (b"github_pat_", MIN_TOKEN_BODY, false),
        4 => (b"Bearer ", 1, true),
        _ => (b"bEaReR_", 1, false),
    };

    let mut raw = [0u8; 40];
    let (pos, expected_word_start) = write_boundary(&mut raw, boundary);
    assert_eq!(at_word_start(&raw[..pos + 1], pos), expected_word_start);

    raw[pos..pos + prefix_bytes.len()].copy_from_slice(prefix_bytes);
    let body_start = pos + prefix_bytes.len();
    let mut k = 0;
    while k < body_len {
        raw[body_start + k] = body_bytes[k];
        k += 1;
    }
    let body_end = body_start + body_len;
    raw[body_end] = suffix;
    let total_len = body_end + 1;
    let slice = &raw[..total_len];

    let extra_tok = usize::from(is_token_byte(suffix));
    let eff_body_len = body_len + extra_tok;
    let span = classify_prefixed_token_span(slice, pos);

    if expected_word_start && eff_body_len >= min_body {
        let (rep_start, rep_end) = span.expect("secret span must be detected");
        let expected_start = if keep_prefix { body_start } else { pos };
        assert_eq!(rep_start, expected_start);
        assert_eq!(rep_end, body_start + eff_body_len);
        assert!(rep_start <= body_start && rep_end >= body_end);
    } else {
        assert!(span.is_none());
    }
}

fn verify_pem_block_invariant(label_kind: u8, key_bytes: [u8; 6], terminated: bool) {
    let label: &[u8] = match label_kind % 4 {
        0 => b"",
        1 => b"RSA ",
        2 => b"OPENSSH ",
        _ => b"EC ",
    };
    let mut raw = [0u8; 96];
    let mut len = 0usize;
    for chunk in [
        b"hdr=".as_slice(),
        PRIVATE_KEY_BEGIN.as_bytes(),
        label,
        PRIVATE_KEY_LABEL_END.as_bytes(),
        b"\n",
        &key_bytes,
    ] {
        raw[len..len + chunk.len()].copy_from_slice(chunk);
        len += chunk.len();
    }
    let secret_end_expected = if terminated {
        for chunk in [
            b"\n".as_slice(),
            PRIVATE_KEY_END.as_bytes(),
            label,
            PRIVATE_KEY_LABEL_END.as_bytes(),
        ] {
            raw[len..len + chunk.len()].copy_from_slice(chunk);
            len += chunk.len();
        }
        let end_here = len;
        raw[len..len + 3].copy_from_slice(b":ok");
        len += 3;
        end_here
    } else {
        len
    };

    let res = classify_private_key_block_end(&raw[..len], 4);
    assert_eq!(res, Ok(secret_end_expected));
}

fn verify_aws_key_invariant(is_asia: bool, body: [u8; 16], trailing: u8) {
    let mut raw = [0u8; 24];
    raw[0] = b'=';
    raw[1..5].copy_from_slice(if is_asia { b"ASIA" } else { b"AKIA" });
    raw[5..21].copy_from_slice(&body);
    raw[21] = trailing;
    let valid_chars = body
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let valid_tail = !is_word_byte(trailing);
    let span = classify_aws_key_span(&raw[..22], 1);
    if valid_chars && valid_tail {
        assert_eq!(span, Some((1, 21)));
    } else {
        assert_eq!(span, None);
    }
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(12)]
fn kani_proof_redact_prefix_and_json_escape_completeness() {
    let b_kind: u8 = kani::any();
    let slashes: u8 = kani::any();
    kani::assume(slashes <= 4);
    let ch: u8 = kani::any();
    kani::assume(ch.is_ascii() && !ch.is_ascii_control());
    let hex: [u8; 4] = kani::any();
    kani::assume(hex.iter().all(|b| b.is_ascii() && !b.is_ascii_control()));

    let boundary = match b_kind % 6 {
        0 => EscapeBoundary::Empty,
        1 => EscapeBoundary::Space,
        2 => EscapeBoundary::Quote,
        3 => {
            kani::assume(is_word_byte(ch));
            EscapeBoundary::WordChar(ch)
        }
        4 => EscapeBoundary::ShortEscape { slashes, code: ch },
        _ => EscapeBoundary::UnicodeEscape { slashes, hex },
    };

    let prefix_kind: u8 = kani::any();
    let body_bytes: [u8; 8] = kani::any();
    kani::assume(body_bytes.iter().all(|b| is_token_byte(*b)));
    let body_len: usize = kani::any();
    kani::assume(body_len <= 8);
    let suffix: u8 = kani::any();
    kani::assume(matches!(suffix, b' ' | b'"' | b',' | b'Z'));

    verify_prefix_and_escape_invariant(boundary, prefix_kind, body_bytes, body_len, suffix);
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(98)]
fn kani_proof_redact_pem_block_completeness() {
    let label_kind: u8 = kani::any();
    let key_bytes: [u8; 6] = kani::any();
    kani::assume(key_bytes.iter().all(|b| b.is_ascii_alphanumeric()));
    let terminated: bool = kani::any();
    verify_pem_block_invariant(label_kind, key_bytes, terminated);
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(24)]
fn kani_proof_redact_aws_key_completeness() {
    let is_asia: bool = kani::any();
    let body: [u8; 16] = kani::any();
    kani::assume(body.iter().all(|b| b.is_ascii() && !b.is_ascii_control()));
    let trailing: u8 = kani::any();
    kani::assume(trailing.is_ascii());
    verify_aws_key_invariant(is_asia, body, trailing);
}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn formal_mirror_redact_prefix_and_json_escape_exhaustive() {
        let mut boundaries = vec![
            EscapeBoundary::Empty,
            EscapeBoundary::Space,
            EscapeBoundary::Quote,
            EscapeBoundary::WordChar(b'a'),
            EscapeBoundary::WordChar(b'_'),
            EscapeBoundary::WordChar(b'9'),
        ];
        for slashes in 0..=4u8 {
            for code in [b'n', b't', b'r', b'b', b'f', b'x', b' '] {
                boundaries.push(EscapeBoundary::ShortEscape { slashes, code });
            }
            for hex in [*b"000a", *b"2028", *b"005F", *b"00zz"] {
                boundaries.push(EscapeBoundary::UnicodeEscape { slashes, hex });
            }
        }
        let body = *b"AbCdEf12";
        for boundary in boundaries {
            for prefix_kind in 0..6u8 {
                for body_len in [0usize, 1, 5, 6, 8] {
                    for suffix in [b' ', b'"', b',', b'Z'] {
                        verify_prefix_and_escape_invariant(
                            boundary,
                            prefix_kind,
                            body,
                            body_len,
                            suffix,
                        );
                    }
                }
            }
        }

        // End-to-end JSON log record multi-escape cross-check on full redact_log_record.
        let secret = "sk-SecretBody998877";
        let nested_json = format!(
            r#"{{"msg":"line1\n{secret}\tBearer tok_abc123\u000aghp_GitHubPat9988","apiKey":"raw-val"}}"#
        );
        let scrubbed = redact_log_record(&nested_json);
        assert!(!scrubbed.contains("SecretBody998877"), "{scrubbed}");
        assert!(!scrubbed.contains("tok_abc123"), "{scrubbed}");
        assert!(!scrubbed.contains("GitHubPat9988"), "{scrubbed}");
        assert!(!scrubbed.contains("raw-val"), "{scrubbed}");
    }

    #[test]
    fn formal_mirror_redact_pem_and_aws_exhaustive() {
        for label_kind in 0..4u8 {
            for terminated in [false, true] {
                verify_pem_block_invariant(label_kind, *b"MIIEvQ", terminated);
                let label = match label_kind {
                    0 => "",
                    1 => "RSA ",
                    2 => "OPENSSH ",
                    _ => "EC ",
                };
                let pem = if terminated {
                    format!(
                        "pre -----BEGIN {label}PRIVATE KEY-----\nSECRETKEYDATA\n-----END {label}PRIVATE KEY----- post"
                    )
                } else {
                    format!("pre -----BEGIN {label}PRIVATE KEY-----\nSECRETKEYDATA_UNTERMINATED")
                };
                let out = redact(&pem);
                assert!(!out.contains("SECRETKEYDATA"), "{out}");
            }
        }
        for is_asia in [false, true] {
            for valid_body in [true, false] {
                let body = if valid_body {
                    *b"IOSFODNN7EXAMPLE"
                } else {
                    *b"iosfodnn7example"
                };
                for trailing in [b' ', b'"', b'A', b'_'] {
                    verify_aws_key_invariant(is_asia, body, trailing);
                }
            }
        }
    }
}
