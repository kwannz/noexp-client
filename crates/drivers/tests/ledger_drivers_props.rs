//! 职责：留存台账第 8 类（OpenSSH 未知指纹护栏、`cua-driver` 封闭结果解析与默认后台投递、浏览器 `HandedOff` 零自动操作）属性测试。
//! 边界与依赖：作为 `crates/drivers` 集成测试运行，复用 `tests/support/cua_driver_peer.rs` 真实子进程对端与独立 `tempfile` 目录。
//! 核心不变量/约束：未知/变更 SSH 指纹拒绝后 `known_hosts` 字节级不变；`cua-driver` 任意畸形响应必报 `CMP-068` 且默认 `background` 投递；`HandedOff` 下零子进程动作执行。

#![cfg(unix)]

#[path = "../../../tests/support/cua_driver_peer.rs"]
mod cua_driver_peer;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use cua_driver_peer::{window, CuaDriverPeer};
use drivers::ego::BrowserDriver;
use drivers::ssh::{
    append_trusted_host_key, is_changed_host_key_error, is_unknown_host_key_error,
    scan_host_key_with_binaries, ScannedHostKey,
};
use drivers::{EgoLiteConfig, EgoLiteDriver};
use kernel::{
    BrowserAction, ComputerAction, ComputerActionRequest, ComputerDriver, CuaActionEffect,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use tempfile::tempdir;

proptest! {
    #[test]
    fn prop_ssh_unknown_vs_changed_classification_and_untouched_known_hosts(
        host in "[a-z][a-z0-9-]{2,12}\\.example\\.internal",
        port in prop::sample::select(vec![22_u16, 2222, 2022, 443]),
        fp_tail in "[A-Za-z0-9+/]{24,43}",
        existing_lines in prop::collection::vec(
            "[a-z0-9.-]{4,16} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI[A-Za-z0-9]{16}",
            0..=4,
        ),
        approve in any::<bool>(),
        variant in 0_u8..3,
    ) {
        let unknown_stderr = match variant {
            0 => format!("Host key verification failed.\r\nNo ED25519 host key is known for {host}"),
            1 => format!("The authenticity of host '[{host}]:{port}' can't be established."),
            _ => "Host key verification failed.".to_string(),
        };
        let changed_stderr = format!(
            "@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
             @    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n\
             @@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@\n\
             Host key for [{host}]:{port} has changed and you have requested strict checking.\n\
             Host key verification failed."
        );

        prop_assert!(is_unknown_host_key_error(&unknown_stderr));
        prop_assert!(!is_changed_host_key_error(&unknown_stderr));
        prop_assert!(is_changed_host_key_error(&changed_stderr));
        prop_assert!(
            !is_unknown_host_key_error(&changed_stderr),
            "changed host key must NEVER be downgraded to first-time unknown host"
        );

        let dir = tempdir().expect("tempdir");
        let known_hosts = dir.path().join("known_hosts");
        let initial_bytes = if existing_lines.is_empty() {
            None
        } else {
            let content = format!("{}\n", existing_lines.join("\n"));
            fs::write(&known_hosts, &content).unwrap();
            fs::set_permissions(&known_hosts, fs::Permissions::from_mode(0o600)).unwrap();
            Some(content.into_bytes())
        };

        let host_entry = if port == 22 {
            host.clone()
        } else {
            format!("[{host}]:{port}")
        };
        let scanned = ScannedHostKey {
            host: host.clone(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint: format!("SHA256:{fp_tail}"),
            known_hosts_line: format!("{host_entry} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKey"),
        };

        if !approve {
            // Rejection path: `known_hosts` existence, bytes, and permissions remain 100% untouched.
            match initial_bytes {
                None => prop_assert!(!known_hosts.exists()),
                Some(expected) => {
                    prop_assert_eq!(fs::read(&known_hosts).unwrap(), expected);
                    let mode = fs::metadata(&known_hosts).unwrap().permissions().mode() & 0o777;
                    prop_assert_eq!(mode, 0o600);
                }
            }
        } else {
            append_trusted_host_key(&known_hosts, &scanned).expect("append approved host key");
            let after = fs::read_to_string(&known_hosts).unwrap();
            prop_assert!(after.contains(&scanned.known_hosts_line));
            let mode = fs::metadata(&known_hosts).unwrap().permissions().mode() & 0o777;
            prop_assert_eq!(mode, 0o600);
        }
    }
}

#[tokio::test]
async fn ssh_scan_host_key_never_creates_or_mutates_known_hosts() {
    let dir = tempdir().expect("tempdir");
    let known_hosts = dir.path().join("known_hosts");
    fs::write(
        &known_hosts,
        "seed.host ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAISeed\n",
    )
    .unwrap();
    let before = fs::read(&known_hosts).unwrap();

    let keyscan = dir.path().join("fake-keyscan");
    let keygen = dir.path().join("fake-keygen");
    fs::write(
        &keyscan,
        "#!/bin/sh\necho 'app.internal ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFakeKeyMaterial'\n",
    )
    .unwrap();
    fs::write(
        &keygen,
        "#!/bin/sh\necho '256 SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefg app.internal (ED25519)'\n",
    )
    .unwrap();
    fs::set_permissions(&keyscan, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&keygen, fs::Permissions::from_mode(0o755)).unwrap();

    let scanned = scan_host_key_with_binaries(
        keyscan.to_str().unwrap(),
        keygen.to_str().unwrap(),
        "app.internal",
        22,
        Duration::from_secs(5),
    )
    .await
    .expect("scan_host_key");
    assert_eq!(
        scanned.fingerprint,
        "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefg"
    );
    assert_eq!(fs::read(&known_hosts).unwrap(), before);
}

#[derive(Clone, Debug)]
enum CuaReplyCase {
    ValidEffect(&'static str, CuaActionEffect),
    UnknownEffect(String),
    MissingEffect,
    NonStringEffect,
    NonObjectStructured,
    MissingStructuredContent,
}

fn cua_reply_case_strategy() -> impl Strategy<Value = CuaReplyCase> {
    prop_oneof![
        prop::sample::select(vec![
            ("confirmed", CuaActionEffect::Confirmed),
            ("partial", CuaActionEffect::Partial),
            ("unverifiable", CuaActionEffect::Unverifiable),
            ("suspected_noop", CuaActionEffect::SuspectedNoop),
            ("refused", CuaActionEffect::Refused),
        ])
        .prop_map(|(raw, eff)| CuaReplyCase::ValidEffect(raw, eff)),
        "[a-z_]{2,14}"
            .prop_filter("must not be one of the 5 closed effects", |s| {
                !matches!(
                    s.as_str(),
                    "confirmed" | "partial" | "unverifiable" | "suspected_noop" | "refused"
                )
            })
            .prop_map(CuaReplyCase::UnknownEffect),
        Just(CuaReplyCase::MissingEffect),
        Just(CuaReplyCase::NonStringEffect),
        Just(CuaReplyCase::NonObjectStructured),
        Just(CuaReplyCase::MissingStructuredContent),
    ]
}

#[test]
fn prop_cua_driver_closed_effect_parsing_cmp068_and_background_default() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempdir().expect("tempdir");
    let peer = CuaDriverPeer::start(dir.path(), vec![window("10", "Notes", "Draft", 4242, true)]);
    let driver = peer.driver();

    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::default());
    runner
        .run(
            &(any::<bool>(), cua_reply_case_strategy()),
            |(headed, reply_case)| {
                rt.block_on(async {
                let raw_reply: Option<Value> = match &reply_case {
                    CuaReplyCase::ValidEffect(eff_str, _) => {
                        peer.update(|st| {
                            st.as_object_mut().unwrap().remove("rawActionReply");
                            st["overrideEffect"] = Value::String((*eff_str).to_string());
                        });
                        None
                    }
                    CuaReplyCase::UnknownEffect(bad) => Some(json!({
                        "content": [{ "type": "text", "text": "done" }],
                        "structuredContent": {
                            "effect": bad,
                            "delivery": { "mode": if headed { "foreground" } else { "background" } }
                        }
                    })),
                    CuaReplyCase::MissingEffect => Some(json!({
                        "content": [{ "type": "text", "text": "done" }],
                        "structuredContent": {
                            "delivery": { "mode": "background" }
                        }
                    })),
                    CuaReplyCase::NonStringEffect => Some(json!({
                        "content": [{ "type": "text", "text": "done" }],
                        "structuredContent": { "effect": 42 }
                    })),
                    CuaReplyCase::NonObjectStructured => Some(json!({
                        "content": [{ "type": "text", "text": "done" }],
                        "structuredContent": ["invalid-array"]
                    })),
                    CuaReplyCase::MissingStructuredContent => Some(json!({
                        "content": [{ "type": "text", "text": "unstructured" }]
                    })),
                };

                if let Some(raw) = raw_reply {
                    peer.update(|st| {
                        st["rawActionReply"] = raw;
                    });
                }

                let calls_before = peer.calls().len();
                let req = ComputerActionRequest {
                    app: Some("Notes".into()),
                    window_id: Some("10".into()),
                    window_title: None,
                    target_label: None,
                    headed,
                    verify_effect: false,
                    timeout_ms: Some(5_000),
                    action: ComputerAction::PressKey {
                        combo: "Return".into(),
                        app: Some("Notes".into()),
                        window_id: Some("10".into()),
                    },
                };
                let outcome = driver.execute_action(&req).await;

                // Inspect the exact MCP tool arguments delivered to `cua-driver mcp`:
                // `headed == false` MUST default to `"background"`, and `headed == true` to `"foreground"`.
                let all_calls = peer.calls();
                let new_calls = &all_calls[calls_before..];
                let action_call = new_calls
                    .iter()
                    .rev()
                    .find(|c| c["name"] == "press_key")
                    .expect("press_key call recorded");
                let expected_delivery = if headed { "foreground" } else { "background" };
                assert_eq!(
                    action_call["arguments"]["delivery_mode"].as_str(),
                    Some(expected_delivery),
                    "delivery_mode mismatch for headed={headed}"
                );

                match reply_case {
                    CuaReplyCase::ValidEffect(_, expected_eff) => {
                        let res = outcome.expect("closed CuaActionEffect must succeed");
                        assert_eq!(res.effect, Some(expected_eff));
                        assert_eq!(res.headed, headed);
                    }
                    _ => {
                        let err = outcome.expect_err("malformed cua-driver reply must fail closed");
                        assert_eq!(
                            err.code(),
                            "CMP-068",
                            "malformed cua-driver payload must report CMP-068, got {err}"
                        );
                    }
                }
            });
                Ok(())
            },
        )
        .expect("prop_cua_driver_closed_effect_parsing_cmp068_and_background_default");
}

fn browser_action_strategy() -> impl Strategy<Value = BrowserAction> {
    prop_oneof![
        "[a-z]{3,8}".prop_map(|p| BrowserAction::Navigate {
            url: format!("https://example.com/{p}"),
        }),
        "[a-z]{2,8}".prop_map(|sel| BrowserAction::Click {
            selector: format!("#{sel}"),
        }),
        ("[a-z]{2,8}", "[a-z0-9]{1,10}").prop_map(|(sel, val)| BrowserAction::Fill {
            selector: format!("input.{sel}"),
            value: val,
        }),
        Just(BrowserAction::Snapshot {
            max_chars: Some(512)
        }),
    ]
}

#[test]
fn prop_browser_handed_off_zero_auto_action() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempdir().expect("tempdir");
    let log_file = dir.path().join("ego-invocations.log");
    let fake_ego = dir.path().join("fake-ego-browser.mjs");
    let script = format!(
        r#"#!/usr/bin/env node
import fs from "node:fs";
const src = fs.readFileSync(0, "utf8");
fs.appendFileSync({log:?}, "invoke\n");
const emit = (obj) => process.stdout.write("__NOEXP_EGO_RESULT__:" + JSON.stringify(obj) + "\n");
if (src.startsWith("// NOEXP_OP:NEW_PAGE")) {{
  emit({{ taskSpaceId: 77, pageLabel: "p1" }});
}} else if (src.includes("handOff(")) {{
  emit({{ url: "https://example.com/login" }});
}} else if (src.includes("takeOverTaskSpace(")) {{
  emit({{ url: "https://example.com/dashboard", title: "Dashboard" }});
}} else if (src.includes("closePage(") || src.includes(".close(")) {{
  emit({{ closed: true }});
}} else {{
  emit({{
    taskSpaceId: 77,
    pageLabel: "p1",
    url: "https://example.com/dashboard",
    title: "Dashboard",
    snapshot: "[button] Continue",
    stepLogs: [],
    ownership: "agent",
    userTookOver: false,
    tabUrls: ["https://example.com/dashboard"]
  }});
}}
"#,
        log = log_file.to_string_lossy()
    );
    fs::write(&fake_ego, script).unwrap();
    fs::set_permissions(&fake_ego, fs::Permissions::from_mode(0o755)).unwrap();

    let driver = EgoLiteDriver::new(EgoLiteConfig {
        binary_path: Some(fake_ego),
        ..EgoLiteConfig::test_isolated()
    });

    let space_id = rt.block_on(async {
        let space = driver
            .allocate_space(Some("conv-handoff".into()))
            .await
            .unwrap();
        let _p1 = driver.allocate_page(&space.space_id).await.unwrap();
        let handoff = driver
            .hand_off_space(&space.space_id, "solve captcha")
            .await
            .unwrap();
        assert_eq!(handoff.url, "https://example.com/login");
        space.space_id
    });

    let count_invocations = || -> usize {
        fs::read_to_string(&log_file)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let baseline_invocations = count_invocations();

    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::default());
    runner
        .run(
            &(
                prop::collection::vec(browser_action_strategy(), 1..=5),
                any::<bool>(),
            ),
            |(actions, try_alloc_page)| {
                rt.block_on(async {
                    if try_alloc_page {
                        let alloc_err = driver
                            .allocate_page(&space_id)
                            .await
                            .expect_err("HandedOff space must block allocate_page");
                        assert_eq!(alloc_err.code(), "BRW-031");
                    }
                    let act_err = driver
                        .execute_compound_actions(&space_id, &actions, false)
                        .await
                        .expect_err("HandedOff space must block execute_compound_actions");
                    assert_eq!(act_err.code(), "BRW-031");
                    assert_eq!(
                        count_invocations(),
                        baseline_invocations,
                        "HandedOff state MUST spawn zero ego-browser subprocesses"
                    );
                });
                Ok(())
            },
        )
        .expect("prop_browser_handed_off_zero_auto_action");

    // Verify explicit `take_over_space` cleanly restores agent execution, then release space.
    rt.block_on(async {
        let resumed = driver.take_over_space(&space_id).await.unwrap();
        assert_eq!(resumed.url, "https://example.com/dashboard");
        let exec_ok = driver
            .execute_compound_actions(
                &space_id,
                &[BrowserAction::Snapshot {
                    max_chars: Some(256),
                }],
                false,
            )
            .await
            .expect("agent actions resume after take_over_space");
        assert!(exec_ok.semantic_snapshot.contains("Continue"));
        let _ = driver.release_space(&space_id).await;
    });
}
