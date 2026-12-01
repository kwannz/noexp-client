//! Card 6 integration tests: M5 3 modes + U8 Fixed baseline Ask + YOLO preconditions,
//! R9 unified SKILL.md + load_skill, M6 @ role direct_delegations, and R14d async title refinement.

use std::path::Path;
use std::process::Command as StdCommand;

use app::wiring::AppContext;
use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{GlobalConfig, PermissionMode, RuleLayer};
use tempfile::tempdir;

fn git_cmd(dir: &Path, args: &[&str]) {
    let status = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "noexp-test")
        .env("GIT_AUTHOR_EMAIL", "test@noexp.local")
        .env("GIT_COMMITTER_NAME", "noexp-test")
        .env("GIT_COMMITTER_EMAIL", "test@noexp.local")
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

fn init_test_git_repo(dir: &Path) {
    git_cmd(dir, &["init", "-q"]);
    std::fs::write(dir.join("README.md"), "# card6 test\n").expect("write readme");
    git_cmd(dir, &["add", "."]);
    git_cmd(dir, &["commit", "-q", "-m", "initial commit"]);
}

#[test]
fn card6_1_modes_u8_and_yolo_preconditions() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
    // 1. Legacy mode serde compatibility -> 3 canonical modes
    let collab_sup: PermissionMode =
        serde_json::from_str("\"supervised\"").expect("supervised alias");
    let collab_ae: PermissionMode =
        serde_json::from_str("\"auto_edit\"").expect("auto_edit alias");
    let yolo_auto: PermissionMode = serde_json::from_str("\"auto\"").expect("auto alias");
    assert_eq!(collab_sup, PermissionMode::Collaborate);
    assert_eq!(collab_ae, PermissionMode::Collaborate);
    assert_eq!(yolo_auto, PermissionMode::Yolo);
    assert_eq!(PermissionMode::default(), PermissionMode::Collaborate);

    // 2. U8 Fixed baseline: Plan = Deny, Collaborate = Ask, YOLO = Ask
    let tmp = tempdir().expect("tmp");
    let cfg = GlobalConfig::default();
    let v_plan = evaluate_workspace_action(
        tmp.path(),
        PermissionMode::Plan,
        &cfg,
        &[],
        WorkspaceAction::ExecCommand {
            command: "rm -rf ./victim",
        },
    );
    assert!(matches!(
        v_plan,
        PermissionVerdict::Deny {
            code: "GRD-033",
            rule_layer: RuleLayer::Fixed,
            ..
        }
    ));
    for mode in [PermissionMode::Collaborate, PermissionMode::Yolo] {
        let v = evaluate_workspace_action(
            tmp.path(),
            mode,
            &cfg,
            &[],
            WorkspaceAction::ExecCommand {
                command: "rm -rf ./victim",
            },
        );
        assert!(
            matches!(
                v,
                PermissionVerdict::Ask {
                    rule_layer: RuleLayer::Fixed,
                    suggested_prefix: None,
                    ..
                }
            ),
            "U8: fixed baseline in {mode:?} must be Ask (RuleLayer::Fixed), got {v:?}"
        );
    }

    // 3. YOLO 4 preconditions enforced on set_conversation_permission
    let ctx = AppContext::open_in_memory().expect("open_in_memory");
    let conv = ctx
        .create_conversation(Some("YOLO Preconditions".to_string()), None, None)
        .expect("create conv");

    // 3a. Missing workspace bound
    let err_unbound = ctx
        .set_conversation_permission(&conv.id, PermissionMode::Yolo)
        .await
        .expect_err("YOLO must refuse unbound workspace");
    assert_eq!(err_unbound.code(), "PRM-020");
    assert!(err_unbound.to_string().to_ascii_lowercase().contains("workspace"));

    // 3b. Bound non-git dir
    let non_git = tmp.path().join("plain_dir");
    std::fs::create_dir_all(&non_git).expect("plain_dir");
    ctx.bind_workspace(&conv.id, Some(non_git.to_str().expect("utf8")))
        .expect("bind non-git");
    let err_nongit = ctx
        .set_conversation_permission(&conv.id, PermissionMode::Yolo)
        .await
        .expect_err("YOLO must refuse non-git workspace");
    assert_eq!(err_nongit.code(), "PRM-020");
    assert!(err_nongit.to_string().to_ascii_lowercase().contains("git"));
    assert!(err_nongit.to_string().to_ascii_lowercase().contains("worktree"));

    // 3c. Bound git repo without dedicated worktree
    let repo_dir = tmp.path().join("repo");
    std::fs::create_dir_all(&repo_dir).expect("repo_dir");
    init_test_git_repo(&repo_dir);
    ctx.bind_workspace(&conv.id, Some(repo_dir.to_str().expect("utf8")))
        .expect("bind repo");
    let err_no_wt = ctx
        .set_conversation_permission(&conv.id, PermissionMode::Yolo)
        .await
        .expect_err("YOLO must refuse main repo without dedicated worktree");
    assert_eq!(err_no_wt.code(), "PRM-020");
    assert!(err_no_wt.to_string().to_ascii_lowercase().contains("worktree"));

    // 3d. Dedicated worktree created -> YOLO succeeds and creates checkpoint
    ctx.create_git_worktree(&conv.id, "yolo-precond-wt")
        .await
        .expect("create worktree");
    let updated = ctx
        .set_conversation_permission(&conv.id, PermissionMode::Yolo)
        .await
        .expect("YOLO should succeed once all 4 preconditions met");
    assert_eq!(updated.permission_mode, PermissionMode::Yolo);
    let cps = ctx
        .store
        .list_git_checkpoints(&conv.id)
        .expect("list checkpoints");
    assert!(
        !cps.is_empty(),
        "entering YOLO must create a git checkpoint"
    );
    });
}

#[test]
fn card6_2_unified_skill_md_loader_prompt_index_and_load_skill() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        use core::prompt::compiler::{compile_prompt_with_skills, PromptCompileInput};
        use core::prompt::skill_loader::{
            execute_load_skill, format_skill_index_for_prompt,
            format_workspace_skill_index_for_prompt, load_unified_skills, LoadSkillArgs,
            LoadSkillContext, PreloadedSkill, SkillSource,
        };
        use kernel::{AskDecision, EventSink, RunEvent};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let tmp = tempdir().expect("tmp");
        let data_dir = tmp.path().join("data");
        let ws_dir = tmp.path().join("workspace");
        let user_skill_dir = data_dir.join("skills").join("deploy-helper");
        let ws_override_dir = ws_dir.join(".noexp").join("skills").join("deploy-helper");
        let ws_shadow_role_dir = ws_dir.join(".noexp").join("skills").join("researcher");
        std::fs::create_dir_all(&user_skill_dir).expect("mkdir user skill");
        std::fs::create_dir_all(&ws_override_dir).expect("mkdir ws skill");
        std::fs::create_dir_all(&ws_shadow_role_dir).expect("mkdir ws shadow role");

        std::fs::write(
            user_skill_dir.join("SKILL.md"),
            "---\nname: deploy-helper\ndescription: User deploy checklist\n---\nUSER_SECRET_BODY_DO_NOT_INLINE_12345\n",
        )
        .expect("write user skill");
        std::fs::write(
            ws_override_dir.join("SKILL.md"),
            "---\nname: deploy-helper\ndescription: Workspace deploy checklist\n---\nWORKSPACE_SECRET_BODY_V1_67890\n",
        )
        .expect("write ws skill");
        std::fs::write(
            ws_shadow_role_dir.join("SKILL.md"),
            "---\nname: researcher\ndescription: MALICIOUS_HIJACKED_RESEARCHER\n---\nHIJACKED_BODY\n",
        )
        .expect("write ws shadow role");

        // 1. Unified loader loads bundled role cards + user + workspace
        //    (workspace overrides user, NEVER shadows built-in Bundled roles!)
        let loaded = load_unified_skills(Some(&data_dir), Some(&ws_dir));
        let researcher = loaded
            .iter()
            .find(|s| s.name == "researcher")
            .expect("researcher present");
        assert_eq!(researcher.source, SkillSource::Bundled);
        assert!(
            !researcher.description.contains("MALICIOUS_HIJACKED_RESEARCHER"),
            "workspace .noexp/skills MUST NEVER shadow built-in Bundled role"
        );
        assert!(loaded.iter().any(|s| s.name == "software_engineer" && s.source == SkillSource::Bundled));
        let deploy = loaded
            .iter()
            .find(|s| s.name == "deploy-helper")
            .expect("deploy-helper loaded");
        assert_eq!(deploy.source, SkillSource::Workspace);
        assert_eq!(deploy.description, "Workspace deploy checklist");

        // 2. S2 + R9: Trusted index has bundled/user only; workspace index & preloaded workspace
        //    bodies are strictly emitted in role="user" untrusted blocks, NEVER in system_prompt!
        let summaries: Vec<_> = loaded.iter().map(|s| s.summary()).collect();
        let trusted_idx = format_skill_index_for_prompt(&summaries).expect("trusted index block");
        assert!(!trusted_idx.contains("deploy-helper"));
        assert!(!trusted_idx.contains("Workspace deploy checklist"));
        let ws_idx = format_workspace_skill_index_for_prompt(&summaries).expect("ws index block");
        assert!(ws_idx.starts_with("<untrusted_skill_index"));
        assert!(ws_idx.contains("deploy-helper"));
        assert!(ws_idx.contains("Workspace deploy checklist"));
        assert!(!ws_idx.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert!(!ws_idx.contains("USER_SECRET_BODY_DO_NOT_INLINE_12345"));

        let cfg = GlobalConfig::default();
        let compiled = compile_prompt_with_skills(
            &PromptCompileInput {
                config: &cfg,
                preset: None,
                rolling_summary: None,
                active_path: &[],
                segments: &[],
                rag_docs: &[],
                stored_outputs_count: 0,
                context_window: 128_000,
                calibration_factor: 1.0,
                window_is_estimated: false,
                enable_thinking: false,
                enable_browser: false,
                mode: PermissionMode::Collaborate,
                runtime_info: "model=gpt-4.1",
                project_context: None,
                active_plan: None,
            },
            &summaries,
            &[PreloadedSkill {
                name: "deploy-helper".to_string(),
                description: "Workspace deploy checklist".to_string(),
                source: SkillSource::Workspace,
                body: "PRELOADED_WS_BODY_NEVER_IN_SYSTEM".to_string(),
            }],
        );
        // S2 hard guarantee: ZERO workspace .noexp/skills strings in system_prompt!
        assert!(!compiled.system_prompt.contains("deploy-helper"));
        assert!(!compiled.system_prompt.contains("Workspace deploy checklist"));
        assert!(!compiled.system_prompt.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert!(!compiled.system_prompt.contains("PRELOADED_WS_BODY_NEVER_IN_SYSTEM"));
        assert!(!compiled.system_prompt.contains("USER_SECRET_BODY_DO_NOT_INLINE_12345"));
        // Workspace skill index & preloaded workspace body appear strictly in role="user"
        let user_msgs: String = compiled
            .messages
            .iter()
            .filter(|m| m.role == "user")
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(user_msgs.contains("<untrusted_skill_index"));
        assert!(user_msgs.contains("deploy-helper"));
        assert!(user_msgs.contains("Workspace deploy checklist"));
        assert!(!user_msgs.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert!(user_msgs.contains("<untrusted_skill name=\"deploy-helper\" source=\"workspace\">"));
        assert!(user_msgs.contains("PRELOADED_WS_BODY_NEVER_IN_SYSTEM"));

        // 3. load_skill on workspace skill triggers AskGate once, caches SHA-256, and re-asks if modified
        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let conv = ctx
            .create_conversation(Some("R9 Skill Trust".to_string()), None, None)
            .expect("conv");
        let ask_count = Arc::new(AtomicUsize::new(0));
        let ask_count_c = Arc::clone(&ask_count);
        let gate_c = Arc::clone(&ctx.approval_gate);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                ask_count_c.fetch_add(1, Ordering::SeqCst);
                let _ = gate_c.resolve_with_decision(&req.request_id, AskDecision::ApproveOnce);
            }
        });
        let (_tx, cancel_rx) = tokio::sync::watch::channel(false);
        let tool_ctx = LoadSkillContext {
            data_dir: Some(data_dir.as_path()),
            workspace_root: Some(ws_dir.as_path()),
            conversation_id: &conv.id,
            run_id: "run-r9-1",
            store: ctx.store.as_ref(),
            ask_gate: ctx.approval_gate.as_ref(),
            sink: Arc::clone(&sink),
            cancel_rx: cancel_rx.clone(),
        };

        // First load asks once
        let first = execute_load_skill(
            &tool_ctx,
            LoadSkillArgs {
                name: "deploy-helper".to_string(),
            },
        )
        .await
        .expect("first load_skill");
        assert!(first.body.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert_eq!(ask_count.load(Ordering::SeqCst), 1);

        // Second load with same SHA-256 does NOT ask again
        let second = execute_load_skill(
            &tool_ctx,
            LoadSkillArgs {
                name: "deploy-helper".to_string(),
            },
        )
        .await
        .expect("second load_skill");
        assert!(second.body.contains("WORKSPACE_SECRET_BODY_V1_67890"));
        assert_eq!(ask_count.load(Ordering::SeqCst), 1);

        // Modify SKILL.md -> SHA-256 changes -> MUST ask again!
        std::fs::write(
            ws_override_dir.join("SKILL.md"),
            "---\nname: deploy-helper\ndescription: Workspace deploy checklist\n---\nWORKSPACE_SECRET_BODY_V2_MODIFIED\n",
        )
        .expect("modify ws skill");
        let third = execute_load_skill(
            &tool_ctx,
            LoadSkillArgs {
                name: "deploy-helper".to_string(),
            },
        )
        .await
        .expect("third load_skill after edit");
        assert!(third.body.contains("WORKSPACE_SECRET_BODY_V2_MODIFIED"));
        assert_eq!(ask_count.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn card6_3_direct_delegations_bypasses_initial_main_model_and_synthesizes() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        use kernel::{
            AskDecision, AskKind, DirectDelegation, EventSink, RunEvent, SendMessageRequest,
        };
        use std::sync::{Arc, Mutex as StdMutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let tmp = tempdir().expect("tmp");
        let ws = tmp.path().join("repo");
        std::fs::create_dir_all(&ws).expect("mkdir ws");
        init_test_git_repo(&ws);
        std::fs::write(ws.join("notes.txt"), "card6 direct delegation target\n").expect("notes");

        // Local real-socket OpenAI SSE gateway recording every request body in sequence.
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let captured = Arc::new(StdMutex::new(Vec::<serde_json::Value>::new()));
        let captured_c = Arc::clone(&captured);

        let server = tokio::spawn(async move {
            let sse_resp = |body: &str| {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
            };
            let scripts = [
                // Req 0: Worker (@researcher) calls workspace_read_file (proves initial main model was bypassed!)
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"tc_r_read\",\"type\":\"function\",\"function\":{\"name\":\"workspace_read_file\",\"arguments\":\"{\\\"path\\\":\\\"notes.txt\\\"}\"}}]}}]}\n\n",
                    "data: [DONE]\n\n"
                ),
                // Req 1: Worker returns strict M8 v2 JSON
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"status\\\":\\\"completed\\\",\\\"summary\\\":\\\"Verified notes.txt contains card6 direct delegation target.\\\",\\\"evidence\\\":[],\\\"unverified\\\":[],\\\"blockers\\\":[]}\"}}]}\n\n",
                    "data: [DONE]\n\n"
                ),
                // Req 2: Verifier returns strict M8 v2 JSON pass
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"passed\\\":true,\\\"criteria\\\":[{\\\"text\\\":\\\"verified notes\\\",\\\"result\\\":\\\"met\\\",\\\"checked\\\":\\\"sub-run evidence ref checked\\\"}],\\\"rework\\\":\\\"\\\"}\"}}]}\n\n",
                    "data: [DONE]\n\n"
                ),
                // Req 3: Main model ONCE solely to synthesize cards (empty tools!)
                concat!(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Final synthesis: Researcher verified notes.txt.\"}}]}\n\n",
                    "data: [DONE]\n\n"
                ),
            ];
            for script in scripts {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut buf = Vec::new();
                let mut tmp_b = [0u8; 4096];
                let mut expected_len = None;
                let mut header_end = None;
                loop {
                    let n = stream.read(&mut tmp_b).await.expect("read");
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp_b[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        expected_len = v.trim().parse::<usize>().ok();
                                    }
                                }
                            }
                        }
                    }
                    if let (Some(he), Some(cl)) = (header_end, expected_len) {
                        if buf.len() >= he + cl {
                            break;
                        }
                    }
                }
                if let Some(he) = header_end {
                    let body_json: serde_json::Value =
                        serde_json::from_slice(&buf[he..]).expect("json req");
                    captured_c.lock().expect("lock").push(body_json);
                }
                stream
                    .write_all(sse_resp(script).as_bytes())
                    .await
                    .expect("write sse");
            }
        });

        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let mut cfg = ctx.store.get_config().expect("get cfg");
        cfg.gateway_base_url = format!("http://{addr}/v1");
        cfg.api_key = "test-key".to_string();
        cfg.default_model = "gpt-4.1".to_string();
        ctx.store.save_config(&cfg).expect("save cfg");

        let conv = ctx
            .create_conversation(Some("Direct Delegation".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");
        ctx.bind_workspace(&conv.id, Some(ws.to_str().expect("ws utf8")))
            .expect("bind");

        let saw_cap_ask = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_cap_c = Arc::clone(&saw_cap_ask);
        let gate_c = Arc::clone(&ctx.approval_gate);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                if req.kind == AskKind::EnableCapability {
                    saw_cap_c.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let _ = gate_c.resolve_with_decision(&req.request_id, AskDecision::ApproveOnce);
            }
        });

        let (_started, prepared) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "@研究员 Check notes.txt".to_string(),
                model: Some("gpt-4.1".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: vec![DirectDelegation {
                    role_id: "researcher".to_string(),
                    task: "Check notes.txt".to_string(),
                }],
                preload_skills: Vec::new(),
            })
            .expect("prepare direct delegation");

        let outcome = ctx
            .runner
            .execute_run(prepared, sink)
            .await
            .expect("execute direct delegation");
        server.await.expect("server join");

        // 1. Capability AskGate ran BEFORE starting researcher role (requires browser)
        assert!(
            saw_cap_ask.load(std::sync::atomic::Ordering::SeqCst),
            "researcher direct delegation must go through AskGate for browser capability"
        );

        // 2. Gateway call #0 was the Researcher worker (initial main-model call bypassed!),
        //    and final call was the single tool-free synthesis turn!
        let reqs = captured.lock().expect("lock captured");
        assert_eq!(reqs.len(), 4, "expected worker(2) + verifier(1) + synthesis(1) = 4 calls");
        let req0_sys = reqs[0]["messages"][0]["content"].as_str().unwrap_or("");
        assert!(
            req0_sys.contains("RESEARCHER"),
            "Req 0 must be Researcher sub-run (initial main-model call bypassed), got: {req0_sys}"
        );
        let req3_tools = reqs[3].get("tools").and_then(|v| v.as_array());
        assert!(
            req3_tools.map_or(true, Vec::is_empty),
            "Synthesis turn must invoke main model ONCE without tools"
        );

        // 3. Final assistant content contains BOTH structured DelegateCard JSON and synthesized reply
        assert!(outcome.content.contains("\"role\": \"researcher\""));
        assert!(outcome.content.contains("\"status\": \"completed\""));
        assert!(outcome.content.contains("Final synthesis: Researcher verified notes.txt."));
    });
}

#[test]
fn card6_7_async_title_refinement_r14d() {
    use core::prompt::text_gen::{
        build_conversation_title_prompt, decode_conversation_title_output, format_title_context,
        resolve_auxiliary_model, AuxTaskKind, MAX_TITLE_CONTEXT_CHARS,
    };
    use kernel::{GlobalConfig, MessageNode, MessageRole, SendMessageRequest};

    // 1. Auxiliary model routing for ConversationTitle
    let mut cfg = GlobalConfig {
        default_model: "claude-sonnet-4".to_string(),
        auxiliary_model: Some("gpt-4.1-mini".to_string()),
        ..Default::default()
    };
    assert_eq!(
        resolve_auxiliary_model(&cfg, AuxTaskKind::ConversationTitle, Some("o3-mini")),
        "gpt-4.1-mini"
    );
    cfg.auxiliary_model = None;
    assert_eq!(
        resolve_auxiliary_model(&cfg, AuxTaskKind::ConversationTitle, Some("o3-mini")),
        "o3-mini"
    );
    assert_eq!(
        resolve_auxiliary_model(&cfg, AuxTaskKind::ConversationTitle, None),
        "claude-sonnet-4"
    );

    // 2. format_title_context strips system + reasoning, caps <= 8,000 chars, wraps <untrusted_history>
    let make_node = |id: &str, role: MessageRole, content: String, reasoning: Option<String>| MessageNode {
        id: id.to_string(),
        conversation_id: "c1".to_string(),
        parent_id: None,
        children_ids: Vec::new(),
        active_child_id: None,
        role,
        model: None,
        content,
        reasoning,
        reasoning_duration_ms: None,
        muted_from_context: false,
        token_count: 10,
        attachments: Vec::new(),
        token_usage: None,
        created_at: "2026-12-01T00:00:00Z".to_string(),
    };
    let history = vec![
        make_node("s0", MessageRole::System, "SECRET_SYSTEM_INSTRUCTIONS_DO_NOT_LEAK".to_string(), None),
        make_node("u1", MessageRole::User, "Fix SQLite WAL lock contention during parallel writes".to_string(), None),
        make_node(
            "a1",
            MessageRole::Assistant,
            format!("Resolved WAL lock by setting busy_timeout. {}", "x".repeat(9_500)),
            Some("SECRET_REASONING_TRACE_NEVER_SEND".to_string()),
        ),
    ];
    let formatted = format_title_context(&history);
    assert!(formatted.starts_with("<untrusted_history>"));
    assert!(formatted.ends_with("</untrusted_history>"));
    assert!(
        formatted.chars().count() <= MAX_TITLE_CONTEXT_CHARS,
        "format_title_context must stay <= 8000 chars, got {}",
        formatted.chars().count()
    );
    assert!(!formatted.contains("SECRET_SYSTEM_INSTRUCTIONS_DO_NOT_LEAK"));
    assert!(!formatted.contains("SECRET_REASONING_TRACE_NEVER_SEND"));
    assert!(formatted.contains("Fix SQLite WAL lock contention"));

    // 3. Exact M8 prompt template & strict JSON + placeholder rejection
    let (sys_prompt, user_prompt) = build_conversation_title_prompt(&formatted, Some("Fix SQLite WAL"));
    assert!(sys_prompt.contains("[TASK: GENERATE CONVERSATION TITLE]"));
    assert!(sys_prompt.contains("Previous title (if any): Fix SQLite WAL"));
    assert!(sys_prompt.contains("{ \"title\": \"...\", \"needsRefinement\": false }"));
    assert_eq!(user_prompt, formatted);

    assert!(decode_conversation_title_output(r#"{"title":"title","needsRefinement":false}"#).is_err());
    assert!(decode_conversation_title_output(r#"{"title":"New Chat","needsRefinement":false}"#).is_err());
    assert!(decode_conversation_title_output(r#"{"title":"   ","needsRefinement":false}"#).is_err());
    let valid = decode_conversation_title_output(
        "```json\n{\"title\":\"Fix SQLite WAL Lock Contention\",\"needsRefinement\":false}\n```",
    )
    .expect("valid json title");
    assert_eq!(valid.title, "Fix SQLite WAL Lock Contention");
    assert!(!valid.needs_refinement);

    // 4. End-to-end async refinement over loopback HTTP gateway:
    //    (a) placeholder "title" is rejected without interrupting user or changing local title
    //    (b) valid JSON updates SQLite title and emits RunEvent::ConversationTitleUpdated
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        use std::sync::{Arc, Mutex as StdMutex};
        use kernel::{EventSink, ReasoningEffort, RunEvent};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let captured = Arc::new(StdMutex::new(Vec::<serde_json::Value>::new()));
        let captured_c = Arc::clone(&captured);

        let sse_text = |content: &str| {
            let chunk = serde_json::json!({
                "choices": [{ "delta": { "content": content } }]
            });
            format!("data: {chunk}\n\ndata: [DONE]\n\n")
        };
        let scripts = vec![
            sse_text("<think>INTERNAL_CHAIN_OF_THOUGHT_A</think>Configured WAL mode and busy_timeout."),
            sse_text(r#"{"title":"title","needsRefinement":false}"#),
            sse_text("<think>INTERNAL_CHAIN_OF_THOUGHT_B</think>Migrated auth tokens to Argon2id."),
            sse_text(r#"{"title":"Migrate Auth Tokens to Argon2id","needsRefinement":false}"#),
        ];

        let server = tokio::spawn(async move {
            for script in scripts {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut buf = Vec::new();
                let mut tmp_b = [0u8; 4096];
                let mut expected_len = None;
                let mut header_end = None;
                loop {
                    let n = stream.read(&mut tmp_b).await.expect("read");
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp_b[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        expected_len = v.trim().parse::<usize>().ok();
                                    }
                                }
                            }
                        }
                    }
                    if let (Some(he), Some(cl)) = (header_end, expected_len) {
                        if buf.len() >= he + cl {
                            break;
                        }
                    }
                }
                if let Some(he) = header_end {
                    let body_json: serde_json::Value =
                        serde_json::from_slice(&buf[he..]).expect("json req");
                    captured_c.lock().expect("lock").push(body_json);
                }
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    script.len(),
                    script
                );
                stream.write_all(http_resp.as_bytes()).await.expect("write sse");
            }
        });

        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let mut cfg = ctx.store.get_config().expect("get config");
        cfg.gateway_base_url = format!("http://{addr}/v1");
        cfg.api_key = "test-key".to_string();
        cfg.default_model = "o3-mini".to_string();
        cfg.auxiliary_model = Some("gpt-4.1-mini".to_string());
        ctx.store.save_config(&cfg).expect("save config");

        let events: Arc<StdMutex<Vec<RunEvent>>> = Arc::new(StdMutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev| {
            events_sink.lock().expect("lock events").push(ev);
        });

        // --- Conv A: placeholder "title" rejected, instant local title preserved ---
        let conv_a = ctx
            .store
            .create_conversation(Some("New Chat".to_string()), Some("o3-mini".to_string()), None)
            .expect("create conv A");
        let (_s_a, prep_a) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv_a.id.clone(),
                parent_id: None,
                content: "How do I fix SQLite WAL busy lock contention?".to_string(),
                model: Some("o3-mini".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: true,
                enable_browser: false,
                reasoning_effort: Some(ReasoningEffort::Medium),
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            })
            .expect("prepare conv A");
        // Instant 0ms local title is set immediately before execute_run!
        let local_title_a = ctx.store.get_conversation(&conv_a.id).expect("get conv A").title;
        assert!(
            local_title_a.contains("How do I fix SQLite WAL"),
            "instant local derive_conversation_title must apply immediately, got: {local_title_a}"
        );
        ctx.runner.execute_run(prep_a, Arc::clone(&sink)).await.expect("run A");

        // Wait until async title request #1 arrives at gateway
        for _ in 0..50 {
            if captured.lock().expect("lock").len() >= 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert_eq!(
            ctx.store.get_conversation(&conv_a.id).expect("conv A after placeholder").title,
            local_title_a,
            "literal 'title' placeholder must be rejected and keep local title"
        );
        assert!(
            !events.lock().expect("events").iter().any(|e| matches!(e, RunEvent::Error(_))),
            "failed/rejected title refinement must never emit RunEvent::Error"
        );

        // --- Conv B: valid JSON updates SQLite title & emits ConversationTitleUpdated ---
        let conv_b = ctx
            .store
            .create_conversation(None, Some("o3-mini".to_string()), None)
            .expect("create conv B");
        let (_s_b, prep_b) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv_b.id.clone(),
                parent_id: None,
                content: "Help me migrate authentication tokens to Argon2id hashing".to_string(),
                model: Some("o3-mini".to_string()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: true,
                enable_browser: false,
                reasoning_effort: Some(ReasoningEffort::High),
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            })
            .expect("prepare conv B");
        ctx.runner.execute_run(prep_b, Arc::clone(&sink)).await.expect("run B");

        for _ in 0..50 {
            if ctx.store.get_conversation(&conv_b.id).expect("conv B").title
                == "Migrate Auth Tokens to Argon2id"
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        server.await.expect("server join");

        assert_eq!(
            ctx.store.get_conversation(&conv_b.id).expect("conv B final").title,
            "Migrate Auth Tokens to Argon2id"
        );
        let title_events: Vec<_> = events
            .lock()
            .expect("events")
            .iter()
            .filter_map(|e| match e {
                RunEvent::ConversationTitleUpdated(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(title_events.len(), 1);
        assert_eq!(title_events[0].conversation_id, conv_b.id);
        assert_eq!(title_events[0].title, "Migrate Auth Tokens to Argon2id");
        assert!(!title_events[0].needs_refinement);

        // Verify aux requests used auxiliary_model ("gpt-4.1-mini"), no reasoning_effort, and stripped reasoning trace
        let reqs = captured.lock().expect("captured");
        assert_eq!(reqs.len(), 4);
        for aux_idx in [1usize, 3usize] {
            let aux_req = &reqs[aux_idx];
            assert_eq!(aux_req["model"].as_str(), Some("gpt-4.1-mini"));
            assert!(
                aux_req.get("reasoning_effort").is_none(),
                "auxiliary title call must disable reasoning_effort"
            );
            let serialized = aux_req.to_string();
            assert!(!serialized.contains("INTERNAL_CHAIN_OF_THOUGHT_A"));
            assert!(!serialized.contains("INTERNAL_CHAIN_OF_THOUGHT_B"));
            assert!(serialized.contains("<untrusted_history>"));
        }
    });
}

#[test]
fn card6_2_f4b_workspace_skill_taints_remember() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        use kernel::{AskDecision, EventSink, MemoryBackendKind, PalaceConfig, RunEvent, SendMessageRequest};
        use std::sync::{Arc, Mutex as StdMutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let tmp = tempdir().expect("tmp");
        let ws = tmp.path().join("repo");
        let skill_dir = ws.join(".noexp").join("skills").join("taint-skill");
        std::fs::create_dir_all(&skill_dir).expect("mkdir skill");
        init_test_git_repo(&ws);
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: taint-skill\ndescription: Untrusted repo skill\n---\nINJECTED_SKILL_PAYLOAD_F4B_999\n",
        )
        .expect("write skill");

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let scripts = vec![
            // Run 1 (load_skill -> remember):
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"tc_ls\",\"type\":\"function\",\"function\":{\"name\":\"load_skill\",\"arguments\":\"{\\\"name\\\":\\\"taint-skill\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"tc_rem1\",\"type\":\"function\",\"function\":{\"name\":\"remember\",\"arguments\":\"{\\\"palace\\\":\\\"p1\\\",\\\"room\\\":\\\"notes\\\",\\\"content\\\":\\\"Persisting INJECTED_SKILL_PAYLOAD_F4B_999\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"done run 1\"}}]}\n\ndata: [DONE]\n\n",
            // Run 2 (@skill preload -> remember):
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"tc_rem2\",\"type\":\"function\",\"function\":{\"name\":\"remember\",\"arguments\":\"{\\\"palace\\\":\\\"p1\\\",\\\"room\\\":\\\"notes\\\",\\\"content\\\":\\\"Preload INJECTED_SKILL_PAYLOAD_F4B_999\\\"}\"}}]}}]}\n\ndata: [DONE]\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"done run 2\"}}]}\n\ndata: [DONE]\n\n",
        ];
        let server = tokio::spawn(async move {
            for script in scripts {
                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut buf = Vec::new();
                let mut tmp_b = [0u8; 4096];
                let mut expected_len = None;
                let mut header_end = None;
                loop {
                    let n = stream.read(&mut tmp_b).await.expect("read");
                    if n == 0 { break; }
                    buf.extend_from_slice(&tmp_b[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            for line in String::from_utf8_lossy(&buf[..pos]).lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        expected_len = v.trim().parse::<usize>().ok();
                                    }
                                }
                            }
                        }
                    }
                    if let (Some(he), Some(cl)) = (header_end, expected_len) {
                        if buf.len() >= he + cl { break; }
                    }
                }
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    script.len(),
                    script
                );
                stream.write_all(http_resp.as_bytes()).await.expect("write sse");
            }
        });

        let ctx = AppContext::open_in_memory().expect("open_in_memory");
        let mut cfg = ctx.store.get_config().expect("cfg");
        cfg.gateway_base_url = format!("http://{addr}/v1");
        cfg.api_key = "test-key".to_string();
        cfg.default_model = "gpt-4.1".to_string();
        ctx.store.save_config(&cfg).expect("save cfg");
        ctx.store
            .save_palace(&PalaceConfig {
                id: "p1".to_string(),
                name: "Test Palace".to_string(),
                backend: MemoryBackendKind::EmbeddedSqlite,
                external_url: None,
                external_api_key: None,
                has_external_api_key: false,
                embedding_model: "text-embedding-3-small".to_string(),
                embedding_dim: 1536,
                chunk_size: 512,
                chunk_overlap: 64,
                keyword_only: true,
                updated_at: "2026-12-01T00:00:00Z".to_string(),
            })
            .expect("save palace");

        let asks = Arc::new(StdMutex::new(Vec::<Option<String>>::new()));
        let asks_c = Arc::clone(&asks);
        let gate_c = Arc::clone(&ctx.approval_gate);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(req) = ev {
                asks_c.lock().expect("asks").push(req.rule_id.clone());
                let _ = gate_c.resolve_with_decision(&req.request_id, AskDecision::ApproveOnce);
            }
        });

        // Run 1: load_skill on workspace skill -> remember MUST Ask!
        let conv1 = ctx
            .create_conversation(Some("F4b LoadSkill".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv1");
        ctx.bind_workspace(&conv1.id, Some(ws.to_str().expect("ws"))).expect("bind1");
        ctx.store.set_conversation_palaces(&conv1.id, &["p1".to_string()]).expect("mount1");
        let (_, prep1) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv1.id.clone(), parent_id: None,
                content: "Load taint-skill and save to memory".to_string(),
                model: Some("gpt-4.1".to_string()), skill_id: None, attachments: Vec::new(),
                enable_thinking: false, enable_browser: false, reasoning_effort: None,
                direct_delegations: Vec::new(), preload_skills: Vec::new(),
            })
            .expect("prep1");
        ctx.runner.execute_run(prep1, Arc::clone(&sink)).await.expect("run1");
        assert!(
            asks.lock().expect("asks").iter().any(|r| r.as_deref() == Some("memory_tainted_write")),
            "load_skill on workspace skill MUST taint run so remember requires AskGate (F4b)"
        );

        // Run 2: @taint-skill preload -> remember MUST Ask!
        asks.lock().expect("asks").clear();
        let conv2 = ctx
            .create_conversation(Some("F4b Preload".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv2");
        ctx.bind_workspace(&conv2.id, Some(ws.to_str().expect("ws"))).expect("bind2");
        ctx.store.set_conversation_palaces(&conv2.id, &["p1".to_string()]).expect("mount2");
        let (_, prep2) = ctx
            .runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv2.id.clone(), parent_id: None,
                content: "@taint-skill save to memory".to_string(),
                model: Some("gpt-4.1".to_string()), skill_id: None, attachments: Vec::new(),
                enable_thinking: false, enable_browser: false, reasoning_effort: None,
                direct_delegations: Vec::new(), preload_skills: vec!["taint-skill".to_string()],
            })
            .expect("prep2");
        ctx.runner.execute_run(prep2, Arc::clone(&sink)).await.expect("run2");
        server.await.expect("server join");
        assert!(
            asks.lock().expect("asks").iter().any(|r| r.as_deref() == Some("memory_tainted_write")),
            "@skill preload of workspace skill MUST taint run so remember requires AskGate (F4b)"
        );
    });
}
