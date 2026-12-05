//! 职责：留存台账第 6 类（脱敏子集）全称属性测试，验证 `kernel::redact` 与 `kernel::redact_log_record` 在任意合成凭据及多层 JSON 转义下零原值泄漏。
//! 边界与依赖：作为 `crates/kernel` 集成测试运行，仅依赖 `kernel` 公共 API、`proptest` 与 `serde_json`，无外部 I/O。
//! 核心不变量/约束：所有已知前缀令牌、AWS AKIA/ASIA、Bearer/Authorization 头、PEM 私钥块及密钥名赋值（含 `\n`/`\uXXXX` 转义与嵌套序列化）均替换为 `[REDACTED]`，同时保留普通计量字段（如 `input_tokens`、`token_count`）。

use kernel::{redact, redact_log_record};
use proptest::prelude::*;
use serde_json::{json, Value};

fn encode_all_unicode_escapes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() * 6);
    for ch in raw.chars() {
        let code = ch as u32;
        if code <= 0xFFFF {
            out.push_str(&format!("\\u{code:04x}"));
        } else {
            let u = code - 0x1_0000;
            let high = 0xD800 + ((u >> 10) & 0x3FF);
            let low = 0xDC00 + (u & 0x3FF);
            out.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
        }
    }
    out
}

fn secret_token_strategy() -> impl Strategy<Value = (String, String)> {
    let prefixed = (
        prop::sample::select(vec![
            "sk-",
            "sk-ant-",
            "sk-proj-",
            "ghp_",
            "gho_",
            "github_pat_",
        ]),
        "[A-Za-z0-9]{8,28}",
    )
        .prop_map(|(prefix, tail)| {
            let full = format!("{prefix}{tail}");
            (full, tail)
        });

    let aws =
        (prop::sample::select(vec!["AKIA", "ASIA"]), "[A-Z0-9]{16}").prop_map(|(prefix, tail)| {
            let full = format!("{prefix}{tail}");
            (full, tail)
        });

    prop_oneof![prefixed, aws]
}

fn secret_field_name_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "api_key",
        "apiKey",
        "API_KEY_ID",
        "access_token",
        "access_tokens",
        "refreshToken",
        "client.secret.id",
        "db.password.value",
        "DBPASSWORD",
        "MYSECRET",
        "OPENAIAPIKEY",
        "GITHUBTOKEN",
        "passphrase",
        "credentials",
        "authorization",
    ])
}

fn benign_measure_name_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "input_tokens",
        "output_tokens",
        "total_tokens",
        "max_tokens",
        "cached_tokens",
        "token_count",
        "MAXTOKENS",
        "key_size",
        "tokens_len",
    ])
}

fn benign_word_name_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["author", "keyboard", "bypass", "passed", "passive"])
}

proptest! {
    #[test]
    fn prop_redact_prefixed_aws_bearer_and_pem_blocks_never_leak(
        (secret_full, secret_canary) in secret_token_strategy(),
        bearer_secret in "SecretBearer_[A-Za-z0-9]{10,24}",
        pem_body in "PemKeyMaterial_[A-Za-z0-9+/]{16,40}",
        pem_closed in any::<bool>(),
        pem_kind in prop::sample::select(vec!["RSA ", "EC ", "OPENSSH ", ""]),
        auth_scheme in prop::sample::select(vec![
            "Bearer",
            "Basic",
            "Token",
            "ApiKey",
            "DPoP",
            "CustomVendorAuth",
        ]),
        auth_part1 in "AuthCredOne_[A-Za-z0-9]{8,16}",
        auth_part2 in "AuthCredTwo_[A-Za-z0-9]{8,16}",
        sep in prop::sample::select(vec![" ", "\n", "\t", "\r", "\\n", "\\t", "\\r"]),
        prose_prefix in "[a-z]{3,10}",
        prose_suffix in "[a-z]{3,10}",
    ) {
        let pem_block = if pem_closed {
            format!(
                "-----BEGIN {pem_kind}PRIVATE KEY-----\n{pem_body}\n-----END {pem_kind}PRIVATE KEY-----"
            )
        } else {
            format!("-----BEGIN {pem_kind}PRIVATE KEY-----\n{pem_body}")
        };

        let auth_header_line = if auth_scheme == "CustomVendorAuth" {
            format!("Authorization: {auth_scheme} {auth_part1} {auth_part2}")
        } else if auth_scheme == "Bearer" {
            format!("Authorization: Bearer {auth_part1}.{auth_part2}")
        } else {
            format!(
                "Authorization: {auth_scheme} {auth_part1}\nAuthorization: \"{auth_scheme} {auth_part1} {auth_part2}\""
            )
        };
        let raw = format!(
            "prefix={prose_prefix}{sep}{secret_full} mid Bearer {bearer_secret}\n{auth_header_line}\nsuffix={prose_suffix} keep=sk-1\n{pem_block}"
        );

        let cleaned = redact(&raw);
        prop_assert!(
            !cleaned.contains(&secret_canary),
            "prefixed/AWS secret canary leaked in: {cleaned}"
        );
        prop_assert!(
            !cleaned.contains(&secret_full),
            "full prefixed/AWS secret leaked in: {cleaned}"
        );
        prop_assert!(
            !cleaned.contains(&bearer_secret),
            "Bearer credential leaked in: {cleaned}"
        );
        prop_assert!(
            !cleaned.contains(&auth_part1) && !cleaned.contains(&auth_part2),
            "Authorization header credential leaked in: {cleaned}"
        );
        prop_assert!(
            !cleaned.contains(&pem_body),
            "PEM private key material leaked in: {cleaned}"
        );
        prop_assert!(cleaned.contains("[REDACTED]"), "missing [REDACTED]");
        let want_pre = format!("prefix={prose_prefix}");
        let want_suf = format!("suffix={prose_suffix}");
        prop_assert!(cleaned.contains(&want_pre), "missing prefix");
        prop_assert!(cleaned.contains(&want_suf), "missing suffix");
        prop_assert!(cleaned.contains("keep=sk-1"), "short non-secret sk-1 altered");
    }

    #[test]
    fn prop_redact_log_record_multilayer_json_escapes_zero_raw_leak(
        (secret_full, secret_canary) in secret_token_strategy(),
        assign_secret in "AssignVal_[A-Za-z0-9]{10,22}",
        secret_key in secret_field_name_strategy(),
        measure_key in benign_measure_name_strategy(),
        benign_key in benign_word_name_strategy(),
        measure_val in 1_u64..500_000,
        benign_val in "[A-Za-z]{4,12}",
        escape_mode in 0_u8..4,
    ) {
        // Construct single-layer and multi-layer JSON-escaped representations of the secret:
        // mode 0: literal newline + secret inside JSON string (`\n` on wire)
        // mode 1: `\uXXXX` Unicode escape of every character in the secret on wire
        // mode 2: doubly-serialized JSON string inside a JSON field (`\"api_key\":\"...\"`)
        // mode 3: `\u000a` escaped newline followed by `\uXXXX`-escaped prefix + tail
        let (wire_line, extra_canary) = match escape_mode {
            0 => {
                let obj = json!({
                    "level": "INFO",
                    "message": format!("header\n{secret_full}\t{secret_key}=\"{assign_secret} tail\""),
                    secret_key: assign_secret,
                    measure_key: measure_val,
                    benign_key: benign_val,
                });
                (obj.to_string(), assign_secret.clone())
            }
            1 => {
                let unicode_secret = encode_all_unicode_escapes(&secret_full);
                let unicode_assign = encode_all_unicode_escapes(&assign_secret);
                let line = format!(
                    r#"{{"level":"WARN","message":"escaped {unicode_secret}","{secret_key}":"{unicode_assign}","{measure_key}":{measure_val},"{benign_key}":"{benign_val}"}}"#
                );
                (line, assign_secret.clone())
            }
            2 => {
                let inner_json = json!({
                    "nested_msg": format!("inner\n{secret_full}"),
                    secret_key: assign_secret,
                })
                .to_string();
                let outer = json!({
                    "level": "ERROR",
                    "payload": inner_json,
                    secret_key: [assign_secret, 987654321_u64],
                    measure_key: measure_val,
                    benign_key: benign_val,
                });
                (outer.to_string(), assign_secret.clone())
            }
            _ => {
                let prefix_len = secret_full.len() - secret_canary.len();
                let escaped_prefix = encode_all_unicode_escapes(&secret_full[..prefix_len]);
                let line = format!(
                    r#"{{"message":"line1\u000a{escaped_prefix}{secret_canary}","{secret_key}":{{"nested":"{assign_secret}"}},"{measure_key}":{measure_val},"{benign_key}":"{benign_val}"}}"#
                );
                (line, assign_secret.clone())
            }
        };

        let multi_record = format!(
            "{wire_line}\nplain {secret_key}={extra_canary} and {secret_full} {measure_key}: {measure_val}\n"
        );
        let redacted = redact_log_record(&multi_record);

        prop_assert!(
            !redacted.contains(&secret_canary),
            "secret canary `{secret_canary}` leaked in redacted record: {redacted}"
        );
        prop_assert!(
            !redacted.contains(&extra_canary),
            "assigned secret `{extra_canary}` leaked in redacted record: {redacted}"
        );
        prop_assert!(!redacted.contains("987654321"));

        let first_line = redacted.lines().next().expect("first JSON line");
        let parsed: Value = serde_json::from_str(first_line).expect("redacted JSON remains valid JSON");
        prop_assert_eq!(parsed.get(secret_key), Some(&Value::String("[REDACTED]".to_string())));
        prop_assert_eq!(parsed.get(measure_key).and_then(Value::as_u64), Some(measure_val));
        prop_assert_eq!(parsed.get(benign_key).and_then(Value::as_str), Some(benign_val.as_str()));

        let decoded_dump = format!("{parsed:?}");
        prop_assert!(!decoded_dump.contains(&secret_canary));
        prop_assert!(!decoded_dump.contains(&extra_canary));
    }

    #[test]
    fn prop_redact_log_record_preserves_empty_and_null_under_secret_keys_and_redacts_scalars(
        secret_key in secret_field_name_strategy(),
        num_secret in 100_000_u64..9_999_999_999,
        bool_secret in any::<bool>(),
    ) {
        let rec_num = json!({ secret_key: num_secret, "empty_key": "" }).to_string();
        let out_num: Value = serde_json::from_str(&redact_log_record(&rec_num)).unwrap();
        prop_assert_eq!(out_num.get(secret_key), Some(&Value::String("[REDACTED]".to_string())));

        let rec_bool = json!({ secret_key: bool_secret }).to_string();
        let out_bool: Value = serde_json::from_str(&redact_log_record(&rec_bool)).unwrap();
        prop_assert_eq!(out_bool.get(secret_key), Some(&Value::String("[REDACTED]".to_string())));

        let rec_null = json!({ secret_key: Value::Null }).to_string();
        let out_null: Value = serde_json::from_str(&redact_log_record(&rec_null)).unwrap();
        prop_assert_eq!(out_null.get(secret_key), Some(&Value::Null));

        let rec_empty = json!({ secret_key: "" }).to_string();
        let out_empty: Value = serde_json::from_str(&redact_log_record(&rec_empty)).unwrap();
        prop_assert_eq!(out_empty.get(secret_key), Some(&Value::String(String::new())));
    }
}
