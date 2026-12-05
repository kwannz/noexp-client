//! 职责：留存台账第 6 类（SSRF 站点策略、权限模式与桥接门禁）全称属性测试。
//! 边界与依赖：作为 `crates/core` 集成测试运行，组合 `core::guard`、`kernel::pi` 与 `drivers::pi` 真实公共边界。
//! 核心不变量/约束：`site_policy` 阻断全部私网/环回/IMDS/CGNAT/Teredo/站点本地/IPv4-mapped 网段；`BeforeToolCallDecision` 在异常/超时/未注册处理器下严格 fail-closed；`Plan` 模式零写入；`AskGate` 隔离 `Fixed` 规则层永不授予跨次豁免。

use std::collections::HashSet;
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core::guard::mode_policy::{
    evaluate_mode_policy, mode_allows, require_mode_capability, M5Action, ModeCapability,
    ModePolicyContext, SubsystemAction,
};
use core::guard::site_policy::{
    check_post_action_navigation, validate_navigation_url, validate_outbound_url, PostNavReview,
};
use core::guard::workspace_sandbox::PermissionVerdict;
use core::guard::{AskGate, AskOutcome};
use drivers::pi::{probe_pi_sandbox_availability, PiBinaryVerification, PiLaunchSpec, PiProcess};
use kernel::pi::{sha256_file, BeforeToolCallDecision, PiBridgeOp};
use kernel::{
    AppError, AskDecision, AskKind, AskRequest, EventSink, GlobalConfig, PermissionMode,
    RiskCategory, RuleLayer, RunEvent, SandboxAvailability,
};
use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::sync::watch;

fn forbidden_ipv4_strategy() -> impl Strategy<Value = Ipv4Addr> {
    prop_oneof![
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(b, c, d)| Ipv4Addr::new(127, b, c, d)),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(b, c, d)| Ipv4Addr::new(10, b, c, d)),
        (16_u8..=31, any::<u8>(), any::<u8>()).prop_map(|(b, c, d)| Ipv4Addr::new(172, b, c, d)),
        (any::<u8>(), any::<u8>()).prop_map(|(c, d)| Ipv4Addr::new(192, 168, c, d)),
        (any::<u8>(), any::<u8>()).prop_map(|(c, d)| Ipv4Addr::new(169, 254, c, d)),
        Just(Ipv4Addr::new(169, 254, 169, 254)),
        (64_u8..=127, any::<u8>(), any::<u8>()).prop_map(|(b, c, d)| Ipv4Addr::new(100, b, c, d)),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(b, c, d)| Ipv4Addr::new(0, b, c, d)),
        (18_u8..=19, any::<u8>(), any::<u8>()).prop_map(|(b, c, d)| Ipv4Addr::new(198, b, c, d)),
        (240_u8..=255, any::<u8>(), any::<u8>()).prop_map(|(a, c, d)| Ipv4Addr::new(a, 0, c, d)),
    ]
}

fn forbidden_ipv6_strategy() -> impl Strategy<Value = Ipv6Addr> {
    prop_oneof![
        Just(Ipv6Addr::LOCALHOST),
        Just(Ipv6Addr::UNSPECIFIED),
        (
            0xfc00_u16..=0xfdff,
            any::<u16>(),
            any::<u16>(),
            any::<u16>()
        )
            .prop_map(|(a, b, c, d)| Ipv6Addr::new(a, b, c, d, 0, 0, 0, 1)),
        (0xfe80_u16..=0xfebf, any::<u16>(), any::<u16>())
            .prop_map(|(a, b, c)| Ipv6Addr::new(a, 0, 0, 0, b, c, 0, 1)),
        (0xfec0_u16..=0xfeff, any::<u16>(), any::<u16>())
            .prop_map(|(a, b, c)| Ipv6Addr::new(a, 0, b, c, 0, 0, 0, 1)),
        (any::<u16>(), any::<u16>(), any::<u16>(), any::<u16>())
            .prop_map(|(c, d, g, h)| Ipv6Addr::new(0x2001, 0x0000, c, d, 0, 0, g, h)),
        (forbidden_ipv4_strategy(), any::<u16>()).prop_map(|(v4, h)| {
            let [a, b, c, d] = v4.octets();
            Ipv6Addr::new(
                0x2002,
                u16::from_be_bytes([a, b]),
                u16::from_be_bytes([c, d]),
                0,
                0,
                0,
                0,
                h,
            )
        }),
        forbidden_ipv4_strategy().prop_map(|v4| {
            let [a, b, c, d] = v4.octets();
            Ipv6Addr::new(
                0x0064,
                0xff9b,
                0,
                0,
                0,
                0,
                u16::from_be_bytes([a, b]),
                u16::from_be_bytes([c, d]),
            )
        }),
        (any::<u16>(), any::<u16>())
            .prop_map(|(g, h)| Ipv6Addr::new(0x0064, 0xff9b, 0x0001, 0, 0, 0, g, h)),
        forbidden_ipv4_strategy().prop_map(|v4| v4.to_ipv6_mapped()),
        (any::<u16>(), any::<u16>())
            .prop_map(|(c, h)| Ipv6Addr::new(0x2001, 0x0db8, c, 0, 0, 0, 0, h)),
    ]
}

fn public_ipv4_strategy() -> impl Strategy<Value = Ipv4Addr> {
    (
        prop::sample::select(vec![1_u8, 8, 9, 23, 52, 93, 140, 151, 208]),
        1_u8..=250,
        1_u8..=250,
        1_u8..=250,
    )
        .prop_map(|(a, b, c, d)| Ipv4Addr::new(a, b, c, d))
}

#[test]
fn prop_site_policy_blocks_all_private_loopback_imds_teredo_and_ipv6_mapped_ranges() {
    let mut runner = TestRunner::new(ProptestConfig::default());
    let strat = (
        forbidden_ipv4_strategy(),
        forbidden_ipv6_strategy(),
        public_ipv4_strategy(),
        prop::sample::select(vec!["http", "https"]),
        prop::option::of(prop::sample::select(vec![80_u16, 443, 1420, 8080, 9000])),
        "/[a-z0-9/_-]{0,20}",
        prop::sample::select(vec![
            "localhost",
            "api.localhost",
            "ip6-localhost",
            "printer.local",
            "metadata.google.internal",
            "router.home.arpa",
        ]),
    );

    runner
        .run(
            &strat,
            |(v4, v6, pub_v4, scheme, port, path, internal_host)| {
                let port_seg = port.map_or_else(String::new, |p| format!(":{p}"));
                let url_v4 = format!("{scheme}://{v4}{port_seg}{path}");
                let url_v6 = format!("{scheme}://[{v6}]{port_seg}{path}");
                let url_host = format!("{scheme}://{internal_host}{port_seg}{path}");
                let url_userinfo_bypass =
                    format!("{scheme}://trusted.example.com@{v4}{port_seg}{path}");

                for forbidden_url in [&url_v4, &url_v6, &url_host, &url_userinfo_bypass] {
                    let nav_err = validate_navigation_url(forbidden_url)
                        .expect_err("forbidden SSRF URL must fail validate_navigation_url");
                    assert!(matches!(nav_err.code(), "BRW-020" | "BRW-021"));

                    let out_err = validate_outbound_url(forbidden_url, None, "NET-040", "NET-041")
                        .expect_err("forbidden SSRF URL must fail validate_outbound_url");
                    assert!(matches!(out_err.code(), "NET-040" | "NET-041"));

                    let mut permitted = HashSet::new();
                    permitted.insert("https://example.com".to_string());
                    let post_nav = check_post_action_navigation(
                        "https://example.com/ok",
                        std::slice::from_ref(forbidden_url),
                        &permitted,
                    );
                    assert!(
                        matches!(post_nav, PostNavReview::SsrfBlocked { .. }),
                        "background tab landing on {forbidden_url} must trigger SsrfBlocked"
                    );
                }

                let public_url = format!("https://{pub_v4}:8443/v1/health");
                let parsed = validate_outbound_url(&public_url, None, "NET-040", "NET-041")
                    .expect("public unicast IPv4 must be allowed");
                assert_eq!(parsed.canonical_origin, format!("https://{pub_v4}:8443"));
                Ok(())
            },
        )
        .expect("prop_site_policy_blocks_all_private_loopback_imds_teredo_and_ipv6_mapped_ranges");
}

#[test]
fn prop_plan_mode_zero_writes_and_before_tool_call_fail_closed() {
    let mut runner = TestRunner::new(ProptestConfig::default());
    let strat = (
        "[a-z0-9_]{1,12}(\\.[a-z]{1,4})?",
        "[a-z0-9_]{1,12}\\.txt",
        prop::sample::select(vec![
            "touch pwned.txt",
            "echo x > out.txt",
            "rm -f notes.txt",
            "git commit -m test",
            "python3 -c 'open(\"x\",\"w\")'",
            "node -e 'process.exit(0)'",
            "sh -c 'id'",
        ]),
        prop::sample::select(vec![
            "rm -rf /",
            "git push --force origin main",
            "git reset --hard",
            "mkfs.ext4 /dev/sda1",
        ]),
        "[A-Za-z0-9 _:-]{1,48}",
        "[a-z_]{3,12}",
        "[a-z0-9]{1,16}",
    );

    runner
        .run(
            &strat,
            |(
                rel_file,
                outside_name,
                mutating_cmd,
                fixed_danger_cmd,
                deny_reason,
                unknown_json_key,
                unknown_json_val,
            )| {
                let dir = tempdir().expect("tempdir");
                let ws = dir.path().join("workspace");
                fs::create_dir_all(&ws).expect("create workspace");
                let seed_path = ws.join("seed.txt");
                fs::write(&seed_path, "immutable-plan-seed").expect("write seed");

                let cfg = GlobalConfig::default();
                let plan_ctx = ModePolicyContext {
                    workspace_root: &ws,
                    mode: PermissionMode::Plan,
                    config: &cfg,
                    session_allowed_prefixes: &["git".to_string(), "echo".to_string()],
                    conversation_file_edits_granted: true,
                };

                let target_rel = Path::new(&rel_file);
                let write_verdict =
                    evaluate_mode_policy(&plan_ctx, M5Action::WriteWorkspace { path: target_rel });
                assert!(matches!(write_verdict, PermissionVerdict::Deny { .. }));

                let cmd_verdict = evaluate_mode_policy(
                    &plan_ctx,
                    M5Action::ExecCommand {
                        command: mutating_cmd,
                    },
                );
                assert!(matches!(cmd_verdict, PermissionVerdict::Deny { .. }));

                for sub in [
                    SubsystemAction::BrowserMutating,
                    SubsystemAction::SshMutating,
                ] {
                    let sub_verdict = evaluate_mode_policy(&plan_ctx, M5Action::Subsystem(sub));
                    assert!(matches!(sub_verdict, PermissionVerdict::Deny { .. }));
                }
                for cap in [
                    ModeCapability::FileWrite,
                    ModeCapability::GitCommit,
                    ModeCapability::ComputerInput,
                ] {
                    assert!(!mode_allows(PermissionMode::Plan, cap));
                    assert!(require_mode_capability(PermissionMode::Plan, cap).is_err());
                }

                let entries: Vec<_> = fs::read_dir(&ws)
                    .unwrap()
                    .map(|e| e.unwrap().file_name())
                    .collect();
                assert_eq!(entries.len(), 1);
                assert_eq!(
                    fs::read_to_string(&seed_path).unwrap(),
                    "immutable-plan-seed"
                );

                let yolo_ctx = ModePolicyContext {
                    mode: PermissionMode::Yolo,
                    ..plan_ctx
                };
                let outside_path = dir.path().join(&outside_name);
                let outside_verdict = evaluate_mode_policy(
                    &yolo_ctx,
                    M5Action::WriteWorkspace {
                        path: &outside_path,
                    },
                );
                assert!(matches!(
                    outside_verdict,
                    PermissionVerdict::Deny {
                        code: "GRD-030",
                        ..
                    }
                ));

                let danger_verdict = evaluate_mode_policy(
                    &yolo_ctx,
                    M5Action::ExecCommand {
                        command: fixed_danger_cmd,
                    },
                );
                assert!(!matches!(danger_verdict, PermissionVerdict::Allow));

                let def = BeforeToolCallDecision::default();
                assert!(!def.allow);
                let explicit_deny = BeforeToolCallDecision::deny(deny_reason.clone());
                assert!(!explicit_deny.allow);
                assert_eq!(explicit_deny.reason.as_deref(), Some(deny_reason.as_str()));

                if unknown_json_key != "allow" {
                    let decoded: BeforeToolCallDecision =
                        serde_json::from_value(json!({ unknown_json_key: unknown_json_val }))
                            .expect("deserialize partial decision");
                    assert!(
                        !decoded.allow,
                        "missing `allow` field must fail-closed to false"
                    );
                }
                Ok(())
            },
        )
        .expect("prop_plan_mode_zero_writes_and_before_tool_call_fail_closed");
}

#[cfg(unix)]
#[test]
fn bridge_before_tool_call_fail_closes_on_missing_handler_error_and_unknown_op() {
    use std::os::unix::fs::PermissionsExt;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let ws = dir.path().join("ws");
        fs::create_dir_all(&ws).unwrap();
        let ext = dir.path().join("ext.ts");
        fs::write(&ext, "// stub\n").unwrap();

        let peer_bin = dir.path().join("fake-pi-bridge-peer");
        let script = r#"#!/usr/bin/env python3
import json, sys
for raw in sys.stdin.buffer:
    req = json.loads(raw.decode("utf-8"))
    if req.get("type") == "probe_bridge":
        title = req["title"]
        ui_req = {"type": "extension_ui_request", "id": "b-" + req["id"], "method": "editor", "title": title, "prefill": json.dumps(req.get("payload", {}))}
        sys.stdout.buffer.write(json.dumps(ui_req).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
        ui_resp = json.loads(sys.stdin.buffer.readline().decode("utf-8"))
        out = {"id": req["id"], "type": "response", "command": "probe_bridge", "success": True, "data": ui_resp}
        sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
        sys.stdout.buffer.flush()
"#;
        fs::write(&peer_bin, script).unwrap();
        fs::set_permissions(&peer_bin, fs::Permissions::from_mode(0o755)).unwrap();
        let sha = sha256_file(&peer_bin).expect("sha256");

        let mut spec = PiLaunchSpec::new(ext, ws);
        spec.explicit_binary = Some(peer_bin);
        spec.verification = PiBinaryVerification::PinnedSha256(sha);
        if !matches!(
            probe_pi_sandbox_availability(),
            SandboxAvailability::Available
        ) {
            spec.sandbox.allow_unsandboxed = true;
        }
        let proc = PiProcess::spawn(&spec, None).expect("spawn peer");

        // Case A: No bridge handler registered -> BeforeToolCall & UserBash must fail-closed (`allow: false`).
        for op in [PiBridgeOp::BeforeToolCall, PiBridgeOp::UserBash] {
            let resp = proc
                .send_command(
                    "probe_bridge",
                    json!({
                        "title": op.editor_title(),
                        "payload": { "toolName": "unknown_tool", "input": {} }
                    }),
                    Duration::from_secs(5),
                )
                .await
                .expect("probe missing handler");
            let val_str = resp.data.unwrap()["value"]
                .as_str()
                .expect("serialized decision")
                .to_string();
            let decision: BeforeToolCallDecision = serde_json::from_str(&val_str).unwrap();
            assert!(!decision.allow, "missing handler must deny {op}");
        }

        // Case B: Bridge handler returns arbitrary `Err(...)` -> fail-closed (`allow: false`).
        proc.set_bridge_handler(Some(Arc::new(|_req| {
            Box::pin(async {
                Err(AppError::Internal("simulated bridge timeout/failure".into()))
            })
        })));
        let resp_err = proc
            .send_command(
                "probe_bridge",
                json!({
                    "title": PiBridgeOp::BeforeToolCall.editor_title(),
                    "payload": { "toolName": "write", "input": { "path": "a.txt" } }
                }),
                Duration::from_secs(5),
            )
            .await
            .expect("probe handler error");
        let decision_err: BeforeToolCallDecision =
            serde_json::from_str(resp_err.data.unwrap()["value"].as_str().unwrap()).unwrap();
        assert!(!decision_err.allow);
        assert!(decision_err
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("simulated bridge timeout/failure")));

        // Case C: Unrecognized bridge op title -> cancelled (`cancelled: true`), never allowed!
        let resp_unknown = proc
            .send_command(
                "probe_bridge",
                json!({
                    "title": "__noexp_bridge_v1__:unknown_future_op",
                    "payload": {}
                }),
                Duration::from_secs(5),
            )
            .await
            .expect("probe unknown bridge op");
        assert_eq!(resp_unknown.data.unwrap()["cancelled"], Value::Bool(true));
    });
}

#[test]
fn prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut runner = TestRunner::new(ProptestConfig::default());

    runner
        .run(
            &(
                prop::collection::vec(
                    prop::sample::select(vec![
                        RuleLayer::Custom,
                        RuleLayer::Default,
                        RuleLayer::Fixed,
                    ]),
                    2..=5,
                ),
                0_usize..5,
            ),
            |(mut layers, force_fixed_idx)| {
                let idx = force_fixed_idx % layers.len();
                layers[idx] = RuleLayer::Fixed;
                if !layers.iter().any(|l| *l != RuleLayer::Fixed) {
                    layers[0] = RuleLayer::Default;
                    layers[1] = RuleLayer::Fixed;
                }

                rt.block_on(async move {
                    let gate = AskGate::new();
                    let events = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
                    let ev_c = Arc::clone(&events);
                    let sink: Arc<dyn EventSink> = Arc::new(move |ev| {
                        ev_c.lock().unwrap().push(ev);
                    });

                    // Pre-cancelled receiver (`CE-03`) exits immediately as `Cancelled`.
                    let (_tx, mut rx) = watch::channel(true);
                    let cancelled_req = AskRequest {
                        request_id: "req-precancel".into(),
                        conversation_id: "conv-prop".into(),
                        space_id: None,
                        kind: AskKind::GuardAction,
                        category: RiskCategory::DeleteData,
                        summary: "rm file".into(),
                        why_asked: "test".into(),
                        rule_id: Some("r".into()),
                        rule_layer: Some(RuleLayer::Default),
                        matched_snippet: None,
                        merged_items: Vec::new(),
                        target_url: None,
                        actions_preview: Vec::new(),
                        created_at: "2026-12-05T00:00:00Z".into(),
                    };
                    let out = gate
                        .ask_and_wait(
                            Some("run-cancel"),
                            cancelled_req,
                            Some(&mut rx),
                            sink.as_ref(),
                        )
                        .await;
                    assert!(matches!(out, AskOutcome::Cancelled));

                    // Concurrent requests sharing `(run_id, kind, category)` mixing non-Fixed & Fixed (`CE-02`).
                    let mut handles = Vec::new();
                    for (i, layer) in layers.iter().copied().enumerate() {
                        let g = gate.clone();
                        let s = Arc::clone(&sink);
                        let req = AskRequest {
                            request_id: format!("req-{i}"),
                            conversation_id: "conv-prop".into(),
                            space_id: None,
                            kind: AskKind::GuardAction,
                            category: RiskCategory::DeleteData,
                            summary: format!("op-{i}"),
                            why_asked: "confirm".into(),
                            rule_id: Some(format!("rule-{i}")),
                            rule_layer: Some(layer),
                            matched_snippet: None,
                            merged_items: Vec::new(),
                            target_url: None,
                            actions_preview: vec![format!("cmd-{i}")],
                            created_at: "2026-12-05T00:00:00Z".into(),
                        };
                        handles.push(tokio::spawn(async move {
                            g.ask_and_wait(Some("run-merge"), req, None, s.as_ref()).await
                        }));
                        tokio::task::yield_now().await;
                    }

                    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
                    while tokio::time::Instant::now() < deadline {
                        let asked = events
                            .lock()
                            .unwrap()
                            .iter()
                            .filter(|e| matches!(e, RunEvent::AskRequired(_)))
                            .count();
                        if asked == handles.len() {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }

                    // Approving all non-Fixed cards with `ApproveForRun` MUST NEVER resolve `Fixed` cards!
                    for card in gate.list_pending() {
                        if card.rule_layer != Some(RuleLayer::Fixed) {
                            gate.resolve_with_decision(&card.request_id, AskDecision::ApproveForRun)
                                .expect("approve non-fixed");
                        }
                    }
                    let remaining_fixed = gate.list_pending();
                    assert!(
                        !remaining_fixed.is_empty()
                            && remaining_fixed
                                .iter()
                                .all(|c| c.rule_layer == Some(RuleLayer::Fixed)),
                        "CE-02 violated: Fixed request merged into or bypassed by non-Fixed ApproveForRun"
                    );

                    // Even passing `ApproveForRun` to a Fixed card downgrades to `ApproveOnce` (no run grant).
                    for card in remaining_fixed {
                        gate.resolve_with_decision(&card.request_id, AskDecision::ApproveForRun)
                            .expect("resolve fixed card");
                    }
                    for h in handles {
                        if let AskOutcome::Approved { decision, .. } = h.await.unwrap() {
                            let _ = decision;
                        } else {
                            panic!("expected Approved");
                        }
                    }

                    // A subsequent Fixed request in the SAME `run-merge` must STILL wait in pending!
                    let g2 = gate.clone();
                    let s2 = Arc::clone(&sink);
                    let follow_up = tokio::spawn(async move {
                        let req = AskRequest {
                            request_id: "req-followup-fixed".into(),
                            conversation_id: "conv-prop".into(),
                            space_id: None,
                            kind: AskKind::GuardAction,
                            category: RiskCategory::DeleteData,
                            summary: "fixed-2".into(),
                            why_asked: "confirm".into(),
                            rule_id: Some("fixed-rule".into()),
                            rule_layer: Some(RuleLayer::Fixed),
                            matched_snippet: None,
                            merged_items: Vec::new(),
                            target_url: None,
                            actions_preview: Vec::new(),
                            created_at: "2026-12-05T00:00:00Z".into(),
                        };
                        g2.ask_and_wait(Some("run-merge"), req, None, s2.as_ref())
                            .await
                    });
                    tokio::task::yield_now().await;
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    let still_pending = gate.list_pending();
                    assert_eq!(
                        still_pending.len(),
                        1,
                        "Fixed layer must never grant run-wide exemption"
                    );
                    gate.resolve_with_decision(&still_pending[0].request_id, AskDecision::ApproveOnce)
                        .unwrap();
                    assert!(matches!(follow_up.await.unwrap(), AskOutcome::Approved { .. }));
                });
                Ok(())
            },
        )
        .expect("prop_ask_gate_fixed_isolation_never_grants_approve_for_run_and_precancelled_exits");
}
