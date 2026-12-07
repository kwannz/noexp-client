//! 职责：端到端验证内置 `pstack` 系统技能注册表、属性规约、原子偏好持久化、沙箱去重及真实 `pi` v1.8.0 线协议路由与 `/skill:` 展开。
//! 边界与依赖：位于 `crates/app/tests`，依赖真实 `third_party/pstack/`、临时文件系统、`AppContext`、`proptest` 与本地 `/v1/responses` 脚本对端。
//! 核心不变量/约束：（1）空库 `list_skills()` 恒为空（`SEED-SKILLS-DEL-01`）；（2）恶意清单与目录遍历一律拦截；（3）真实 `pi` 请求携带路由指令并在禁用包后彻底移除。

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app::pi::system_skills::{
    apply_preloaded_skills_with_portable, sanitize_skill_name, SystemSkillRegistry,
};
use kernel::{
    sha256_hex, AppError, EventSink, PiDiscoveredSkill, RunEvent, RunPhase, SendMessageRequest,
    Skill, SkillCategory, SystemSkillPackStatus, SystemSkillPrefOp, DEFAULT_MODEL_ID,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::Notify;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn sample_user_skill(id: &str, title: &str) -> Skill {
    Skill {
        id: id.to_string(),
        title: title.to_string(),
        subtitle: format!("User skill {title}"),
        icon: "sparkles".to_string(),
        system_prompt: format!("Follow user skill {id}."),
        enabled_tools: Vec::new(),
        default_model: DEFAULT_MODEL_ID.to_string(),
        category: SkillCategory::Custom,
        tags: Vec::new(),
        version: "1.0.0".to_string(),
        recommended_role: None,
        allowed_tools: Vec::new(),
        checklist: Vec::new(),
        usage_count: 0,
        updated_at: String::new(),
    }
}

fn is_valid_slug(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && !s.ends_with('-')
        && !s.contains("--")
}

fn skill_manifest_entry(id: &str, relative_path: &str, sha256: &str) -> Value {
    json!({
        "id": id,
        "name": id,
        "kind": "orchestrator",
        "category": "development",
        "uiDescription": "test skill",
        "disableModelInvocation": true,
        "relativePath": relative_path,
        "referenceFiles": [],
        "sha256": sha256,
    })
}

fn init_test_pack(
    root: &Path,
    orchestrator_id: &str,
    skills: Value,
    include_license: bool,
) -> PathBuf {
    let pack = root.join("pstack");
    fs::create_dir_all(pack.join("adapter")).expect("adapter dir");
    fs::create_dir_all(pack.join("skills")).expect("skills dir");
    fs::write(pack.join("adapter/noexp-adapter.md"), "# Adapter\n").expect("write adapter");
    if include_license {
        fs::write(pack.join("LICENSE"), "MIT License\n").expect("write license");
    }
    fs::write(
        pack.join("manifest.json"),
        json!({
            "schemaVersion": 1,
            "packId": "pstack",
            "version": "0.1.0",
            "license": "MIT",
            "adapterRelativePath": "adapter/noexp-adapter.md",
            "orchestratorSkillId": orchestrator_id,
            "skills": skills,
        })
        .to_string(),
    )
    .expect("write manifest");
    pack
}

async fn send_turn_and_wait(
    ctx: &app::wiring::AppContext,
    conv_id: &str,
    content: &str,
    preload: Vec<String>,
) -> kernel::RunStartedResponse {
    let done = Arc::new(Notify::new());
    let done_c = Arc::clone(&done);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::Phase(p) = ev {
            if p.phase == RunPhase::Completed || p.phase == RunPhase::Failed {
                done_c.notify_one();
            }
        }
    });
    let started = ctx
        .send_message(
            SendMessageRequest {
                conversation_id: conv_id.to_string(),
                parent_id: None,
                content: content.to_string(),
                model: Some(DEFAULT_MODEL_ID.into()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: preload,
            },
            sink,
        )
        .expect("send_message");
    tokio::time::timeout(Duration::from_secs(20), done.notified())
        .await
        .expect("live pi turn must finish within 20s");
    started
}

#[test]
fn proptest_sanitize_skill_name_produces_idempotent_valid_slugs() {
    let mut runner = TestRunner::new(Config::with_cases(128));
    runner
        .run(&"\\PC{0,100}", |raw| {
            let slug = sanitize_skill_name(&raw);
            assert!(
                is_valid_slug(&slug),
                "sanitized slug '{slug}' from '{raw:?}' violated slug invariant"
            );
            assert_eq!(
                sanitize_skill_name(&slug),
                slug,
                "sanitize_skill_name must be idempotent for '{slug}'"
            );
            Ok(())
        })
        .expect("proptest arbitrary sanitize_skill_name");

    runner
        .run(&"[a-z0-9]{1,8}(-[a-z0-9]{1,8}){0,4}", |valid_hyphenated| {
            assert_eq!(
                sanitize_skill_name(&valid_hyphenated),
                valid_hyphenated,
                "valid hyphenated slug must be preserved verbatim"
            );
            Ok(())
        })
        .expect("proptest hyphen preservation");
}

#[test]
fn proptest_apply_preloaded_skills_preserves_order_dedups_user_wins_and_respects_disabled() {
    let tmp = tempdir().expect("tempdir");
    let reg = SystemSkillRegistry::with_roots(tmp.path(), vec![repo_root()]);
    let pack = reg
        .loaded_pack_if_ready()
        .expect("bundled pstack pack must be ready");
    let user_dir = tmp.path().join("user_skills");
    let user_skills = vec![
        sample_user_skill("architect", "Custom Architect"),
        sample_user_skill("custom_helper", "Custom Helper"),
    ];

    let pool = prop::sample::select(vec![
        "architect".to_string(),
        "@skill:architect".to_string(),
        "/skill:Custom Architect".to_string(),
        "custom_helper".to_string(),
        "/skill:custom-helper".to_string(),
        "tdd".to_string(),
        "@skill:tdd".to_string(),
        "how".to_string(),
        "why".to_string(),
        "unknown-skill".to_string(),
    ]);
    let strategy = (
        prop::collection::vec(pool, 0..=8),
        prop::bool::ANY,
        prop::bool::ANY,
    );
    let mut runner = TestRunner::new(Config::with_cases(96));
    runner
        .run(&strategy, |(requested, disable_tdd, has_slash_prefix)| {
            let mut disabled = BTreeSet::new();
            if disable_tdd {
                disabled.insert("tdd".to_string());
            }
            let base_prompt = if has_slash_prefix {
                "/skill:existing Inspect this"
            } else {
                "Inspect this"
            };
            let out = apply_preloaded_skills_with_portable(
                base_prompt,
                &requested,
                &user_skills,
                &user_dir,
                &[],
                Some(pack),
                &disabled,
            );

            let mut expected_order: Vec<String> = Vec::new();
            for raw in &requested {
                let tok = raw
                    .strip_prefix("@skill:")
                    .or_else(|| raw.strip_prefix("/skill:"))
                    .unwrap_or(raw);
                let canon = match tok {
                    "architect" | "Custom Architect" => Some("architect"),
                    "custom_helper" | "custom-helper" => Some("custom-helper"),
                    "tdd" if !disable_tdd => Some("tdd"),
                    "how" => Some("how"),
                    "why" => Some("why"),
                    _ => None,
                };
                if let Some(name) = canon {
                    if !expected_order.iter().any(|x| x == name) {
                        expected_order.push(name.to_string());
                    }
                }
            }

            if disable_tdd {
                assert!(
                    !out.contains("/skill:tdd") && !out.contains("- tdd:"),
                    "disabled skill tdd must never be preloaded: {out}"
                );
            }

            if expected_order.is_empty() {
                assert_eq!(out, base_prompt);
            } else if expected_order.len() == 1 && !has_slash_prefix {
                assert_eq!(out, format!("/skill:{} {}", expected_order[0], base_prompt));
            } else {
                if has_slash_prefix {
                    assert!(
                        out.starts_with(base_prompt),
                        "leading /skill: prompt must remain at byte 0: {out}"
                    );
                    assert!(
                        out.contains("\n\n<preloaded_skills>\n")
                            && out.ends_with("</preloaded_skills>"),
                        "leading /skill: prompt must append <preloaded_skills> block: {out}"
                    );
                } else {
                    assert!(
                        out.starts_with("<preloaded_skills>"),
                        "multi-skill prompt must prepend <preloaded_skills>: {out}"
                    );
                    assert!(out.ends_with(base_prompt));
                }
                let mut prev_pos = 0;
                for name in &expected_order {
                    let needle = format!("- {name}: ");
                    let matches: Vec<_> = out.match_indices(&needle).collect();
                    assert_eq!(
                        matches.len(),
                        1,
                        "expected exactly 1 entry for {name}: {out}"
                    );
                    assert!(
                        matches[0].0 >= prev_pos,
                        "order must be preserved for {name}: {out}"
                    );
                    prev_pos = matches[0].0;
                    if name == "architect" {
                        let expected_user_path = user_dir.join("architect").join("SKILL.md");
                        assert!(
                            out.contains(&format!("- architect: {}", expected_user_path.display())),
                            "user skill must win precedence over bundled system skill: {out}"
                        );
                    }
                }
            }
            Ok(())
        })
        .expect("proptest apply_preloaded_skills");
}

#[test]
fn leading_slash_skill_coexists_with_preload_skills() {
    let tmp = tempdir().expect("tempdir");
    let reg = SystemSkillRegistry::with_roots(tmp.path(), vec![repo_root()]);
    let pack = reg.loaded_pack_if_ready().expect("pack ready");
    let out = apply_preloaded_skills_with_portable(
        "/skill:poteto-mode Build a cache",
        &["tdd".into()],
        &[],
        &tmp.path().join("user_skills"),
        &[],
        Some(pack),
        &BTreeSet::new(),
    );
    assert!(
        out.starts_with("/skill:poteto-mode Build a cache\n\n<preloaded_skills>\n"),
        "leading /skill:poteto-mode must stay at byte 0 with appended preloaded block: {out}"
    );
    assert!(out.contains("- tdd: "));
    assert!(out.ends_with("</preloaded_skills>"));
}

#[test]
fn bundled_pstack_loads_all_60_skills_reads_content_and_rejects_bad_packs() {
    let tmp = tempdir().expect("tempdir");
    let reg = SystemSkillRegistry::with_roots(tmp.path(), vec![repo_root()]);
    let catalog = reg.catalog().expect("load bundled catalog");
    assert_eq!(catalog.status, SystemSkillPackStatus::Ready);
    assert_eq!(catalog.pack_id, "pstack");
    assert_eq!(catalog.license, "MIT");
    assert_eq!(
        catalog.skills.len(),
        60,
        "bundled pstack must expose 60 skills"
    );
    assert!(
        catalog.skills.iter().all(|s| s.enabled),
        "all 60 skills must start enabled"
    );
    assert!(
        catalog
            .skills
            .iter()
            .all(|s| !s.description.to_ascii_lowercase().contains("harness")),
        "UI descriptions must not contain banned internal jargon"
    );

    let poteto = reg
        .read_skill_content("poteto-mode")
        .expect("read poteto-mode");
    assert_eq!(poteto.id, "poteto-mode");
    assert_eq!(poteto.slash_command, "/skill:poteto-mode");
    assert!(poteto.markdown.contains("# Poteto mode"));
    assert!(!poteto.relative_files.is_empty());

    for bad_id in ["nonexistent-skill", "../LICENSE", "../../Cargo.toml", ""] {
        let err = reg
            .read_skill_content(bad_id)
            .expect_err("unknown or traversal skill ID must fail");
        assert!(
            matches!(err, AppError::NotFound(_)),
            "expected NotFound for '{bad_id}', got {err:?}"
        );
    }

    let missing_root = tmp.path().join("empty_root");
    fs::create_dir_all(&missing_root).expect("empty root");
    let missing_reg = SystemSkillRegistry::with_roots(&tmp.path().join("m_pi"), vec![missing_root]);
    let missing_cat = missing_reg.catalog().expect("missing catalog");
    assert!(
        matches!(
            missing_cat.status,
            SystemSkillPackStatus::Unavailable { .. }
        ),
        "missing pack must report Unavailable, got {:?}",
        missing_cat.status
    );
    assert!(missing_cat.skills.is_empty());
    for bad_slug in ["", "../evil", "BAD", "a--b", "trail-"] {
        let err = missing_reg
            .apply_pref_op(SystemSkillPrefOp::SetSkillEnabled {
                id: bad_slug.into(),
                enabled: false,
            })
            .expect_err("invalid slug must be rejected even when pack is unavailable");
        assert!(
            matches!(err, AppError::InvalidInput(_)),
            "expected InvalidInput for '{bad_slug}', got {err:?}"
        );
    }

    fs::write(tmp.path().join("outside.md"), "secret").expect("outside");

    let trav_root = tmp.path().join("corrupt_root");
    init_test_pack(
        &trav_root,
        "evil",
        json!([skill_manifest_entry(
            "evil",
            "../../outside.md",
            &sha256_hex(b"secret")
        )]),
        true,
    );
    let trav_cat = SystemSkillRegistry::with_roots(&tmp.path().join("c_pi"), vec![trav_root])
        .catalog()
        .expect("corrupt catalog");
    assert!(matches!(
        trav_cat.status,
        SystemSkillPackStatus::Corrupted { ref code, .. } if code == "PI-090"
    ));

    let flat_root = tmp.path().join("flat_skill_root");
    let flat_pack = init_test_pack(
        &flat_root,
        "poteto-mode",
        json!([skill_manifest_entry(
            "poteto-mode",
            "skills/foo.md",
            &sha256_hex(b"# flat")
        )]),
        true,
    );
    fs::write(flat_pack.join("skills/foo.md"), "# flat").expect("write flat md");
    let flat_cat = SystemSkillRegistry::with_roots(&tmp.path().join("flat_pi"), vec![flat_root])
        .catalog()
        .expect("flat catalog");
    assert!(matches!(
        flat_cat.status,
        SystemSkillPackStatus::Corrupted { ref code, .. } if code == "PI-090"
    ));

    let tamper_root = tmp.path().join("tamper_root");
    let orig_body = b"---\nname: poteto-mode\n---\n# Original\n";
    let tamper_pack = init_test_pack(
        &tamper_root,
        "poteto-mode",
        json!([skill_manifest_entry(
            "poteto-mode",
            "skills/poteto-mode/SKILL.md",
            &sha256_hex(orig_body)
        )]),
        true,
    );
    fs::create_dir_all(tamper_pack.join("skills/poteto-mode")).expect("skill dir");
    fs::write(
        tamper_pack.join("skills/poteto-mode/SKILL.md"),
        b"---\nname: poteto-mode\n---\n# Tampered\n",
    )
    .expect("write tampered");
    let tamper_cat =
        SystemSkillRegistry::with_roots(&tmp.path().join("tamper_pi"), vec![tamper_root])
            .catalog()
            .expect("tamper catalog");
    assert!(matches!(
        tamper_cat.status,
        SystemSkillPackStatus::Corrupted { ref code, ref reason }
            if code == "PI-090" && reason.contains("sha256")
    ));

    let no_lic_root = tmp.path().join("no_license_root");
    let no_lic_pack = init_test_pack(
        &no_lic_root,
        "poteto-mode",
        json!([skill_manifest_entry(
            "poteto-mode",
            "skills/poteto-mode/SKILL.md",
            &sha256_hex(orig_body)
        )]),
        false,
    );
    fs::create_dir_all(no_lic_pack.join("skills/poteto-mode")).expect("skill dir");
    fs::write(no_lic_pack.join("skills/poteto-mode/SKILL.md"), orig_body).expect("write skill");
    let no_lic_cat =
        SystemSkillRegistry::with_roots(&tmp.path().join("no_lic_pi"), vec![no_lic_root])
            .catalog()
            .expect("no_lic catalog");
    assert!(matches!(
        no_lic_cat.status,
        SystemSkillPackStatus::Corrupted { ref code, .. } if code == "PI-090"
    ));

    #[cfg(unix)]
    {
        for (label, target) in [
            ("escape_sym", tmp.path().join("outside.md")),
            ("internal_sym", PathBuf::from("../../LICENSE")),
        ] {
            let sym_root = tmp.path().join(label);
            let sym_pack = init_test_pack(
                &sym_root,
                "poteto-mode",
                json!([skill_manifest_entry(
                    "poteto-mode",
                    "skills/poteto-mode/SKILL.md",
                    &sha256_hex(b"MIT License\n")
                )]),
                true,
            );
            fs::create_dir_all(sym_pack.join("skills/poteto-mode")).expect("sym skill");
            std::os::unix::fs::symlink(&target, sym_pack.join("skills/poteto-mode/SKILL.md"))
                .expect("create symlink");
            let sym_cat = SystemSkillRegistry::with_roots(
                &tmp.path().join(format!("{label}_pi")),
                vec![sym_root],
            )
            .catalog()
            .expect("sym catalog");
            assert!(
                matches!(
                    sym_cat.status,
                    SystemSkillPackStatus::Corrupted { ref code, ref reason }
                        if code == "PI-090" && reason.contains("symlink")
                ),
                "{label} must report Corrupted PI-090 symlink error, got {:?}",
                sym_cat.status
            );
        }
    }

    let bad_prefs_dir = tmp.path().join("bad_prefs_pi");
    fs::create_dir_all(&bad_prefs_dir).expect("bad prefs dir");
    fs::write(bad_prefs_dir.join("system_skills_prefs.json"), "{not-json").expect("corrupt prefs");
    let bad_prefs_reg = SystemSkillRegistry::with_roots(&bad_prefs_dir, vec![repo_root()]);
    assert_eq!(
        bad_prefs_reg
            .catalog()
            .expect_err("invalid prefs JSON must error")
            .code(),
        "PI-091"
    );
    assert_eq!(
        bad_prefs_reg
            .read_only_access_if_ready()
            .expect_err("read_only_access_if_ready must propagate PI-091")
            .code(),
        "PI-091"
    );
    let recovered = bad_prefs_reg
        .apply_pref_op(SystemSkillPrefOp::ResetDefaults)
        .expect("ResetDefaults must recover corrupted prefs JSON");
    assert!(recovered.preferences.pack_enabled);
    assert!(recovered.preferences.disabled_ids.is_empty());
    assert!(bad_prefs_reg.catalog().is_ok());
}

#[test]
fn prefs_update_is_idempotent_persists_atomically_and_controls_launch_resolution() {
    let tmp = tempdir().expect("tempdir");
    let pi_dir = tmp.path().join("pi");
    fs::create_dir_all(&pi_dir).expect("pi_dir");
    let prefs_file = pi_dir.join("system_skills_prefs.json");

    let reg = SystemSkillRegistry::with_roots(&pi_dir, vec![repo_root()]);
    let default_launch = reg.resolve_for_root_turn().expect("default launch");
    assert!(default_launch.read_only_root.is_some());
    assert_eq!(
        default_launch.pi_skill_args.len(),
        1,
        "all-enabled state must pass 1 skills directory arg"
    );
    assert!(default_launch.auto_routing_mandate.is_some());

    let cat1 = reg
        .apply_pref_op(SystemSkillPrefOp::SetSkillEnabled {
            id: "architect".into(),
            enabled: false,
        })
        .expect("disable architect");
    assert_eq!(cat1.preferences.disabled_ids, vec!["architect"]);
    let bytes_after_first = fs::read(&prefs_file).expect("prefs persisted");
    let mtime_after_first = fs::metadata(&prefs_file)
        .expect("meta")
        .modified()
        .expect("mtime");

    std::thread::sleep(Duration::from_millis(20));
    let cat2 = reg
        .apply_pref_op(SystemSkillPrefOp::SetSkillEnabled {
            id: "architect".into(),
            enabled: false,
        })
        .expect("idempotent second disable");
    assert_eq!(cat2.preferences.disabled_ids, vec!["architect"]);
    assert_eq!(
        fs::read(&prefs_file).expect("prefs reread"),
        bytes_after_first
    );
    assert_eq!(
        fs::metadata(&prefs_file)
            .expect("meta2")
            .modified()
            .expect("mtime2"),
        mtime_after_first,
        "idempotent update must short-circuit disk write"
    );

    let reloaded = SystemSkillRegistry::with_roots(&pi_dir, vec![repo_root()]);
    let launch_59 = reloaded.resolve_for_root_turn().expect("59-skill launch");
    assert_eq!(
        launch_59.pi_skill_args.len(),
        59,
        "disabling 1 skill must pass 59 explicit skill directories"
    );
    assert!(
        !launch_59
            .pi_skill_args
            .iter()
            .any(|p| p.ends_with("architect")),
        "disabled architect dir must be omitted"
    );
    assert_eq!(launch_59.denied_skill_dirs.len(), 1);
    assert!(launch_59.denied_skill_dirs[0].ends_with("architect"));
    assert!(launch_59.disabled_ids.contains("architect"));
    let (_, access_denied) = reloaded
        .read_only_access_if_ready()
        .expect("read_only_access")
        .expect("read_only_access present");
    assert_eq!(access_denied, launch_59.denied_skill_dirs);
    let mandate_59 = launch_59
        .auto_routing_mandate
        .expect("mandate still active when poteto-mode enabled");
    assert!(mandate_59.contains("Disabled skills (do not load): architect."));
    assert!(
        !mandate_59.contains("`architect`"),
        "disabled skill must be filtered out of direct-routing list: {mandate_59}"
    );
    assert!(mandate_59.contains("`how`"));

    reloaded
        .apply_pref_op(SystemSkillPrefOp::SetSkillEnabled {
            id: "poteto-mode".into(),
            enabled: false,
        })
        .expect("disable poteto-mode");
    let launch_no_orch = reloaded
        .resolve_for_root_turn()
        .expect("no orchestrator launch");
    assert!(
        launch_no_orch.auto_routing_mandate.is_none(),
        "disabling poteto-mode must suppress auto-routing mandate"
    );
    assert_eq!(launch_no_orch.pi_skill_args.len(), 58);

    let all_ids: Vec<String> = reloaded
        .catalog()
        .expect("catalog")
        .skills
        .into_iter()
        .map(|s| s.id)
        .collect();
    for id in &all_ids {
        reloaded
            .apply_pref_op(SystemSkillPrefOp::SetSkillEnabled {
                id: id.clone(),
                enabled: false,
            })
            .expect("disable all skills");
    }
    let launch_none = reloaded
        .resolve_for_root_turn()
        .expect("all-disabled launch");
    assert!(launch_none.read_only_root.is_none());
    assert!(launch_none.denied_skill_dirs.is_empty());
    assert!(launch_none.pi_skill_args.is_empty());
    assert!(launch_none.auto_routing_mandate.is_none());
    assert!(reloaded
        .read_only_access_if_ready()
        .expect("read_only_access")
        .is_none());

    reloaded
        .apply_pref_op(SystemSkillPrefOp::SetPackEnabled { enabled: false })
        .expect("disable pack");
    let launch_off = reloaded
        .resolve_for_root_turn()
        .expect("pack disabled launch");
    assert!(launch_off.read_only_root.is_none());
    assert!(launch_off.pi_skill_args.is_empty());
    assert!(launch_off.auto_routing_mandate.is_none());
    assert!(reloaded
        .read_only_access_if_ready()
        .expect("read_only_access")
        .is_none());

    let reset = reloaded
        .apply_pref_op(SystemSkillPrefOp::ResetDefaults)
        .expect("reset defaults");
    assert!(reset.preferences.pack_enabled);
    assert!(reset.preferences.auto_route_mandate);
    assert!(reset.preferences.disabled_ids.is_empty());
    assert_eq!(
        reloaded
            .resolve_for_root_turn()
            .expect("restored")
            .pi_skill_args
            .len(),
        1
    );
}

fn extract_input_text(body: &Value) -> String {
    serde_json::to_string(&body["input"]).expect("serialize captured input")
}

#[test]
fn live_pi_routes_system_skills_expands_preloaded_skill_and_honors_pack_disable() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let address = listener.local_addr().expect("address");
        let (captured, server_task) = responses::scripted(
            listener,
            vec![
                responses::completed("resp_1", responses::message("Routing observed.")),
                responses::completed("resp_2", responses::message("Architect applied.")),
                responses::completed("resp_3", responses::message("Pack disabled ok.")),
            ],
        );

        let ctx = support::context(&dir.path().join("data"), address, "temporary-test-value");

        assert!(
            ctx.list_skills().expect("list_skills").is_empty(),
            "SEED-SKILLS-DEL-01: fresh SQLite user skills must remain empty"
        );
        let sys_cat = ctx.list_system_skills().expect("list_system_skills");
        assert_eq!(sys_cat.status, SystemSkillPackStatus::Ready);
        assert_eq!(sys_cat.skills.len(), 60);

        let conv = ctx
            .create_conversation(
                Some("System Skills Live Pi".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
            )
            .expect("create conv");

        send_turn_and_wait(&ctx, &conv.id, "Inspect architecture", Vec::new()).await;
        let turn2 = send_turn_and_wait(&ctx, &conv.id, "Design a cache", vec!["architect".into()]).await;

        let saved_user_id = turn2.user_message_id.expect("turn2 user message id");
        let saved_user = ctx
            .store
            .get_message_node(&saved_user_id)
            .expect("read saved turn2 user message");
        assert_eq!(
            saved_user.content, "Design a cache",
            "preload_skills must expand on wire only without mutating saved SQLite user message"
        );

        let updated = ctx
            .update_system_skill_state(SystemSkillPrefOp::SetPackEnabled { enabled: false })
            .expect("disable system skills pack");
        assert!(!updated.preferences.pack_enabled);

        send_turn_and_wait(&ctx, &conv.id, "Plain hello", Vec::new()).await;

        server_task.await.expect("scripted gateway join");
        ctx.shutdown().await.expect("shutdown AppContext");

        let reqs = captured.lock().expect("lock captured");
        assert_eq!(reqs.len(), 3, "expected 3 captured /v1/responses requests");

        let instr_1 = reqs[0]["instructions"]
            .as_str()
            .expect("turn1 instructions");
        assert!(
            instr_1.contains("<EXTREMELY_IMPORTANT>"),
            "turn1 instructions must include <EXTREMELY_IMPORTANT>: {instr_1}"
        );
        assert!(
            instr_1.contains("poteto-mode/SKILL.md"),
            "turn1 instructions must reference poteto-mode/SKILL.md: {instr_1}"
        );
        assert!(
            instr_1.contains("noexp-adapter.md"),
            "turn1 instructions must reference noexp-adapter.md: {instr_1}"
        );
        assert!(
            extract_input_text(&reqs[0]).contains("Inspect architecture"),
            "turn1 input must carry user prompt"
        );

        let input_2 = extract_input_text(&reqs[1]);
        assert!(
            input_2.contains("Design a cache"),
            "turn2 input must retain user prompt: {input_2}"
        );
        assert!(
            input_2.contains("Before writing code, trace every system the change touches"),
            "turn2 input must contain pi's native /skill:architect expansion: {input_2}"
        );

        let instr_3 = reqs[2]["instructions"].as_str().unwrap_or("");
        let sys_input_3 = reqs[2]["input"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item.get("role").and_then(Value::as_str) == Some("system"))
            .map(|item| serde_json::to_string(item).expect("serialize system item"))
            .collect::<Vec<_>>()
            .join("\n");
        let combined_sys_3 = format!("{instr_3}\n{sys_input_3}");
        assert!(
            !combined_sys_3.contains("<EXTREMELY_IMPORTANT>"),
            "turn3 system prompt must drop auto-routing mandate after pack disable: {combined_sys_3}"
        );
        assert!(
            !combined_sys_3.contains("poteto-mode/SKILL.md"),
            "turn3 system prompt must not reference poteto-mode/SKILL.md after pack disable"
        );
        assert!(
            !combined_sys_3.contains("noexp-adapter.md"),
            "turn3 system prompt must not reference noexp-adapter.md after pack disable"
        );
    });
}

#[test]
fn proptest_three_tier_preloaded_skills_precedence() {
    let tmp = tempdir().expect("tempdir");
    let reg = SystemSkillRegistry::with_roots(tmp.path(), vec![repo_root()]);
    let pack = reg
        .loaded_pack_if_ready()
        .expect("bundled pstack pack must be ready");
    let user_dir = tmp.path().join("user_skills");
    let user_skills = vec![sample_user_skill("architect", "User Architect")];
    let portable_tdd = tmp.path().join("ws/.agents/skills/tdd/SKILL.md");
    let portable_only = tmp.path().join("ws/.agents/skills/ws-guide/SKILL.md");
    let portable_skills = vec![
        PiDiscoveredSkill {
            name: "architect".into(),
            description: "Portable architect shadowed by user".into(),
            path: tmp
                .path()
                .join("ws/.agents/skills/architect/SKILL.md")
                .to_string_lossy()
                .into_owned(),
            scope: "workspace".into(),
        },
        PiDiscoveredSkill {
            name: "tdd".into(),
            description: "Portable tdd overriding pstack".into(),
            path: portable_tdd.to_string_lossy().into_owned(),
            scope: "workspace".into(),
        },
        PiDiscoveredSkill {
            name: "ws-guide".into(),
            description: "Portable workspace guide".into(),
            path: portable_only.to_string_lossy().into_owned(),
            scope: "workspace".into(),
        },
    ];

    let pool = prop::sample::select(vec![
        "@skill:architect".to_string(),
        "/skill:tdd".to_string(),
        "@skill:ws-guide".to_string(),
        "how".to_string(),
        "why".to_string(),
    ]);
    let mut runner = TestRunner::new(Config::with_cases(64));
    runner
        .run(
            &(prop::collection::vec(pool, 2..=6), prop::bool::ANY),
            |(requested, disable_why)| {
                let mut disabled = BTreeSet::new();
                if disable_why {
                    disabled.insert("why".to_string());
                }
                let out = apply_preloaded_skills_with_portable(
                    "Check precedence",
                    &requested,
                    &user_skills,
                    &user_dir,
                    &portable_skills,
                    Some(pack),
                    &disabled,
                );
                if out.starts_with("<preloaded_skills>") {
                    if requested.iter().any(|r| r.contains("architect")) {
                        assert!(out.contains(&format!(
                            "- architect: {}",
                            user_dir.join("architect/SKILL.md").display()
                        )));
                    }
                    if requested.iter().any(|r| r.contains("tdd")) {
                        assert!(out.contains(&format!("- tdd: {}", portable_tdd.display())));
                    }
                    if requested.iter().any(|r| r.contains("ws-guide")) {
                        assert!(out.contains(&format!("- ws-guide: {}", portable_only.display())));
                    }
                    if disable_why {
                        assert!(!out.contains("- why:"));
                    }
                }
                Ok(())
            },
        )
        .expect("proptest 3-tier precedence");
}

#[test]
fn live_pi_v180_combines_pstack_and_workspace_portable_skill_preload() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempdir().expect("tempdir");
        let ws = dir.path().join("workspace");
        let skill_dir = ws.join(".agents/skills/ws-portable");
        fs::create_dir_all(&skill_dir).expect("skill dir");
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: ws-portable\ndescription: \"Workspace portable skill\"\n---\nPORTABLE_BODY_MARKER_V180\n",
        )
        .expect("write portable SKILL.md");

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let address = listener.local_addr().expect("address");
        let (captured, server_task) = responses::scripted(
            listener,
            vec![responses::completed(
                "resp_portable_1",
                responses::message("Combined skill turn ok."),
            )],
        );

        let ctx = support::context(&dir.path().join("data"), address, "temporary-test-value");
        let conv = ctx
            .store
            .create_conversation_in_workspace(
                Some("Cross Alignment Live Pi".into()),
                Some(DEFAULT_MODEL_ID.into()),
                None,
                &ws.to_string_lossy(),
            )
            .expect("create conv in workspace");

        send_turn_and_wait(&ctx, &conv.id, "Run portable check", vec!["ws-portable".into()]).await;

        server_task.await.expect("scripted gateway join");
        ctx.shutdown().await.expect("shutdown AppContext");

        let reqs = captured.lock().expect("lock captured");
        assert_eq!(reqs.len(), 1);
        let instr = reqs[0]["instructions"].as_str().unwrap_or("");
        assert!(instr.contains("<EXTREMELY_IMPORTANT>"));
        assert!(instr.contains("noexp-adapter.md"));
        let input = extract_input_text(&reqs[0]);
        assert!(
            input.contains("PORTABLE_BODY_MARKER_V180"),
            "expected pi v1.8.0 to expand workspace portable skill on wire: {input}"
        );
    });
}
