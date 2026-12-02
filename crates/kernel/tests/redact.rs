//! XC-07: `kernel::redact` is the one redactor; it covers every shape the three former word
//! lists (log reader, feedback ingest, hook command summary) covered, plus the GitHub token
//! families the log list missed. All secret strings below are obviously fake test values.

use kernel::redact;

#[track_caller]
fn assert_redacted(raw: &str, secret: &str, kept: &[&str]) {
    let out = redact(raw);
    assert!(!out.contains(secret), "{secret:?} survived in {out:?}");
    assert!(out.contains("[REDACTED]"), "no marker in {out:?}");
    for k in kept {
        assert!(out.contains(k), "surrounding text {k:?} lost in {out:?}");
    }
}

#[test]
fn token_shapes_are_redacted_and_surrounding_text_is_kept() {
    for (raw, secret) in [
        ("call with sk-FAKEtestKEY0000 failed", "FAKEtestKEY0000"),
        ("call with sk-ant-FAKEtest0000 failed", "FAKEtest0000"),
        ("call with sk-proj-FAKEtest0000 failed", "FAKEtest0000"),
        ("call with ghp_FAKEtest0000abcd failed", "FAKEtest0000abcd"),
        ("call with gho_FAKEtest0000abcd failed", "FAKEtest0000abcd"),
        (
            "call with github_pat_FAKE_test_0000 failed",
            "FAKE_test_0000",
        ),
        (
            "call with AKIAFAKETEST00000000 failed",
            "AKIAFAKETEST00000000",
        ),
        ("call with bearer_FAKEtest failed", "FAKEtest"),
    ] {
        assert_redacted(raw, secret, &["call with ", " failed"]);
    }
    assert_eq!(
        redact("Authorization: Bearer FAKE.tok-en/0= next"),
        "Authorization: Bearer [REDACTED] next"
    );
}

#[test]
fn secret_assignments_in_text_json_env_and_debug_output_are_redacted() {
    for (raw, secret, kept) in [
        ("x api_key=FAKEv1 y", "FAKEv1", "api_key="),
        ("x apiKey: FAKEv2 y", "FAKEv2", "apiKey:"),
        (
            "{\"apiKey\":\"FAKEv3\",\"code\":\"NET-021\"}",
            "FAKEv3",
            "\"code\":\"NET-021\"",
        ),
        ("x-api-key: FAKEv4", "FAKEv4", "x-api-key:"),
        ("password=FAKEv5; ok", "FAKEv5", "; ok"),
        ("GITHUB_TOKEN=FAKEv6 git push", "FAKEv6", "git push"),
        ("client_secret = \"FAKEv7\"", "FAKEv7", "client_secret"),
        ("https://h/p?token=FAKEv8&page=2", "FAKEv8", "&page=2"),
        ("{\"msg\":\"api_key=\\\"FAKEv9\\\"\"}", "FAKEv9", "\"msg\""),
    ] {
        assert_redacted(raw, secret, &[kept]);
    }
}

#[test]
fn private_key_blocks_are_removed_whole() {
    let raw = "before -----BEGIN OPENSSH PRIVATE KEY-----\nFAKEb64line\n-----END OPENSSH PRIVATE KEY----- after";
    assert_eq!(redact(raw), "before [REDACTED] after");
    assert_eq!(
        redact("x -----BEGIN PRIVATE KEY-----\\nFAKEunterminated"),
        "x [REDACTED]"
    );
}

#[test]
fn ordinary_text_that_resembles_a_secret_is_left_alone() {
    for raw in [
        "task-1234abcd and desk-lamp and risk-free",
        "{\"input_tokens\":120,\"token_count\":5,\"has_api_key\":true}",
        "{\"timestamp\":\"2026-12-02T12:39:39Z\",\"level\":\"INFO\"}",
        "a short sk-1 mention",
        "中文 sk-混合 文本 key：值",
        "-----BEGIN CERTIFICATE----- public -----END CERTIFICATE-----",
    ] {
        assert_eq!(redact(raw), raw);
    }
}

#[test]
fn tokens_right_after_an_escape_sequence_are_redacted() {
    for (raw, secret) in [
        ("line1\\nsk-FAKEafterNEWLINE00", "FAKEafterNEWLINE00"),
        ("col\\tghp_FAKEafterTAB0000", "FAKEafterTAB0000"),
        ("row\\rgho_FAKEafterCR00000", "FAKEafterCR00000"),
        ("esc\\u000bsk-FAKEafterUNICODE0", "FAKEafterUNICODE0"),
        ("key\\nAKIAFAKETEST00000000 x", "AKIAFAKETEST00000000"),
    ] {
        assert_redacted(raw, secret, &[]);
    }
    // An escaped backslash followed by a letter is not an escape sequence before the token.
    assert_eq!(
        redact("dir\\\\nsk-notAtWordStart"),
        "dir\\\\nsk-notAtWordStart"
    );
}

#[test]
fn json_log_records_are_redacted_per_field_value_and_keep_their_shape() {
    let record = concat!(
        r#"{"timestamp":"2026-12-02T12:00:00Z","fields":{"message":"a\nsk-FAKEjsonNEWLINE0 b","#,
        r#""api_key":"FAKE json field","input_tokens":120,"quote":"say \"hi\""},"target":"t"}"#,
        "\n",
        "not json sk-FAKEplainTEXT00\n",
    );
    let out = kernel::redact_log_record(record);
    assert_eq!(
        out,
        concat!(
            r#"{"timestamp":"2026-12-02T12:00:00Z","fields":{"message":"a\n[REDACTED] b","#,
            r#""api_key":"[REDACTED]","input_tokens":120,"quote":"say \"hi\""},"target":"t"}"#,
            "\n",
            "not json [REDACTED]\n",
        )
    );
}

#[test]
fn hook_command_style_assignments_whose_name_contains_a_secret_word_are_redacted() {
    // Names that merely CONTAIN key/token/secret/pass/credential/auth, as the former hook
    // command list matched; none of these ends with a listed word.
    for (raw, secret, kept) in [
        (
            "PASSPHRASE=FAKEphrase0 ./deploy.sh",
            "FAKEphrase0",
            "./deploy.sh",
        ),
        ("API_KEY_ID=FAKEkeyid0 make", "FAKEkeyid0", "make"),
        ("OPENAI_CREDENTIALS=FAKEcreds0 run", "FAKEcreds0", "run"),
        ("TOKEN_VALUE=FAKEtok0 run", "FAKEtok0", "run"),
        ("SECRET_ACCESS=FAKEsec0 run", "FAKEsec0", "run"),
        ("AUTH_HEADER=FAKEauth0 run", "FAKEauth0", "run"),
        ("DB_PASS=123456 psql", "123456", "psql"),
    ] {
        assert_redacted(raw, secret, &[kept]);
    }
}

#[test]
fn quoted_secret_values_with_spaces_are_redacted_whole() {
    assert_eq!(
        redact(r#"{"api_key":"FAKE value with spaces","code":"NET-021"}"#),
        r#"{"api_key":"[REDACTED]","code":"NET-021"}"#
    );
    assert_eq!(
        redact("client_secret = 'FAKE single quoted value' next"),
        "client_secret = '[REDACTED]' next"
    );
    assert_eq!(
        redact(r#"{"msg":"password=\"FAKE escaped quoted value\" tail"}"#),
        r#"{"msg":"password=\"[REDACTED]\" tail"}"#
    );
    assert_eq!(
        redact(r#"{"token":"FAKE \"inner\" quote"}"#),
        r#"{"token":"[REDACTED]"}"#
    );
}

#[test]
fn authorization_credentials_are_redacted_for_any_scheme() {
    for (raw, expected) in [
        (
            "Authorization: Basic FAKEb64dXNlcjpwYXNz next",
            "Authorization: Basic [REDACTED] next",
        ),
        (
            "authorization: Token FAKEtokenValue next",
            "authorization: Token [REDACTED] next",
        ),
        (
            "Proxy-Authorization: Digest FAKEdigest next",
            "Proxy-Authorization: Digest [REDACTED] next",
        ),
        (
            "Authorization: Bearer FAKE.bearer-value next",
            "Authorization: Bearer [REDACTED] next",
        ),
        // A scheme we do not know: the scheme and the rest of the header value go.
        (
            "Authorization: Custom-Scheme FAKEcustomCred next",
            "Authorization: [REDACTED]",
        ),
        (
            r#"{"Authorization":"Basic FAKEb64json"}"#,
            r#"{"Authorization":"Basic [REDACTED]"}"#,
        ),
    ] {
        assert_eq!(redact(raw), expected, "input {raw:?}");
    }
}

#[test]
fn log_record_values_of_any_type_under_a_secret_name_are_redacted_whole() {
    for (raw, expected) in [
        (r#"{"password":123456}"#, r#"{"password":"[REDACTED]"}"#),
        (
            r#"{"api_key":["FAKE plain"]}"#,
            r#"{"api_key":"[REDACTED]"}"#,
        ),
        (r#"{"auth":{"x":"FAKE"}}"#, r#"{"auth":"[REDACTED]"}"#),
        (
            r#"{"fields":{"access_token":-1.5e3,"pwd":true,"n":1},"t":"x"}"#,
            r#"{"fields":{"access_token":"[REDACTED]","pwd":"[REDACTED]","n":1},"t":"x"}"#,
        ),
        (
            r#"{"secret": [1, {"a": [2]}] ,"k":"v"}"#,
            r#"{"secret": "[REDACTED]" ,"k":"v"}"#,
        ),
    ] {
        assert_eq!(kernel::redact_log_record(raw), expected, "input {raw:?}");
    }
    assert_eq!(redact("password: 123456 next"), "password: [REDACTED] next");
}

#[test]
fn secret_words_match_whole_name_segments_not_substrings() {
    let plain = concat!(
        r#"{"input_tokens":120,"output_tokens":7,"total_tokens":127,"max_tokens":4096,"#,
        r#""token_count":5,"cached_tokens":3,"author":"Ann","keyboard":"US","#,
        r#""bypass":"on","passed":4,"passive":"yes","monkey":"m"}"#
    );
    assert_eq!(kernel::redact_log_record(plain), plain);
    assert_eq!(
        redact("author=Ann keyboard=US bypass=1 passed=3 total_tokens=9"),
        "author=Ann keyboard=US bypass=1 passed=3 total_tokens=9"
    );
    for name in [
        "api_token",
        "access_token",
        "refresh_token",
        "auth_token",
        "accessToken",
        "APIKey",
        "x-api-key",
        "client.secret",
        "DB_PASSWORD",
        "PASSPHRASE",
        "OPENAI_CREDENTIALS",
        "authToken",
    ] {
        let out = redact(&format!("{name}=FAKEvalue0 tail"));
        assert_eq!(out, format!("{name}=[REDACTED] tail"), "name {name:?}");
    }
}

#[test]
fn an_unknown_authorization_scheme_loses_the_whole_rest_of_the_header_value() {
    for (raw, expected) in [
        (
            "Authorization: Custom FAKE part2",
            "Authorization: [REDACTED]",
        ),
        (
            "Authorization: Custom FAKE part2 part3\nnext line",
            "Authorization: [REDACTED]\nnext line",
        ),
        (
            "x-authorization: FAKEnoScheme FAKEpart2\tFAKEpart3",
            "x-authorization: [REDACTED]",
        ),
        (
            r#"{"msg":"Authorization: Custom FAKE part2","code":"NET-021"}"#,
            r#"{"msg":"Authorization: [REDACTED]","code":"NET-021"}"#,
        ),
    ] {
        assert_eq!(redact(raw), expected, "input {raw:?}");
    }
    assert_eq!(
        kernel::redact_log_record(
            "{\"fields\":{\"message\":\"Authorization: Custom FAKE part2\"},\"t\":\"x\"}\n"
        ),
        "{\"fields\":{\"message\":\"Authorization: [REDACTED]\"},\"t\":\"x\"}\n"
    );
}

#[test]
fn dotted_secret_names_in_text_are_redacted() {
    for name in [
        "client.secret.id",
        "db.password.value",
        "app.api_key.v2",
        "headers.x-api-key",
    ] {
        for sep in ["=", ": ", " = "] {
            let raw = format!("{name}{sep}FAKEvalue0 tail");
            assert_eq!(
                redact(&raw),
                format!("{name}{sep}[REDACTED] tail"),
                "input {raw:?}"
            );
        }
    }
    assert_eq!(
        kernel::redact_log_record(r#"{"msg":"client.secret.id=FAKEvalue0 tail"}"#),
        r#"{"msg":"client.secret.id=[REDACTED] tail"}"#
    );
    assert_eq!(
        redact("usage.input.tokens=12 author.name=Ann"),
        "usage.input.tokens=12 author.name=Ann"
    );
}

#[test]
fn plural_secret_names_are_redacted() {
    for name in [
        "access_tokens",
        "tokens",
        "api_keys",
        "secrets",
        "credentials",
        "refreshTokens",
        "GITHUB_TOKENS",
    ] {
        let out = redact(&format!("{name}=FAKEvalue0 tail"));
        assert_eq!(out, format!("{name}=[REDACTED] tail"), "name {name:?}");
        let json = format!(r#"{{"{name}":["FAKEvalue0"],"m":"x"}}"#);
        assert_eq!(
            kernel::redact_log_record(&json),
            format!(r#"{{"{name}":"[REDACTED]","m":"x"}}"#),
            "json name {name:?}"
        );
    }
}

#[test]
fn run_together_secret_names_are_redacted() {
    for name in [
        "DBPASSWORD",
        "MYSECRET",
        "OPENAIAPIKEY",
        "GITHUBTOKEN",
        "MYTOKEN",
        "userpasswd",
        "keypassphrase",
        "awscredential",
        "sshprivatekey",
        "AWSACCESSKEY",
        "myauthtoken",
        "oauthaccesstoken",
        "googlerefreshtoken",
        "serviceapitoken",
        "proxybearertoken",
        "SLACK_BOTTOKEN",
    ] {
        let out = redact(&format!("{name}=FAKEvalue0 tail"));
        assert_eq!(out, format!("{name}=[REDACTED] tail"), "name {name:?}");
        let json = format!(r#"{{"{name}":12345,"m":"x"}}"#);
        assert_eq!(
            kernel::redact_log_record(&json),
            format!(r#"{{"{name}":"[REDACTED]","m":"x"}}"#),
            "json name {name:?}"
        );
    }
}

#[test]
fn usage_and_ordinary_names_stay_readable() {
    let names = [
        "input_tokens",
        "output_tokens",
        "total_tokens",
        "max_tokens",
        "min_tokens",
        "cached_tokens",
        "prompt_tokens",
        "completion_tokens",
        "reasoning_tokens",
        "used_tokens",
        "remaining_tokens",
        "limit_tokens",
        "budget_tokens",
        "token_count",
        "tokens_count",
        "tokens_len",
        "tokens_length",
        "tokens_size",
        "tokens_limit",
        "tokens_total",
        "inputTokens",
        "MAXTOKENS",
        "INPUTTOKENS",
        "author",
        "keyboard",
        "bypass",
        "passed",
        "passive",
        "monkey",
    ];
    for name in names {
        let raw = format!("{name}=17 tail");
        assert_eq!(redact(&raw), raw, "text name {name:?}");
        let json = format!(r#"{{"{name}":17,"s":"v"}}"#);
        assert_eq!(kernel::redact_log_record(&json), json, "json name {name:?}");
    }
}
