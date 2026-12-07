//! 职责：阶段 3B-2 安全红队对抗与存量 SQLite 到 `pi` JSONL v3 全量迁移端到端验收套件（`PI-REDTEAM-01` / `PI-STORE-01`）。
//! 边界与依赖：位于 `crates/app/tests`，驱动真实 `pi` v1.7.0 侧车、`sandbox-exec`、`PiGatewayProxy`、`AppContext` 与真实 SQLite。
//! 核心不变量/约束：恶意工作区 `.pi/` 扩展与 MCP 零加载；指向密钥与 `~/.ssh` 的符号链接双重阻断；子进程 `env` 零令牌/API Key 泄露；桥接超时或断连一律 fail-closed 拒止；`Plan` 零写入；LAN 拒绝桌面专属命令；存量分支/草稿/定时/群聊无损幂等迁移。
#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use std::fs;
use std::future::Future;
#[cfg(unix)]
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Command as StdCommand;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{AppContext, Command, SecretBackendMode};
use drivers::pi::{
    current_pi_platform_key, embedded_pi_manifest, probe_pi_sandbox_availability, PiBridgeHandler,
    PiBridgeRequest, PiLaunchSpec, PiProcess, PiSandboxPolicy, PiSessionTarget,
};
use kernel::pi::GatewayCredentials;
use kernel::{
    AppError, AppResult, CompactionLevel, CompactionSegment, CredentialProvider, EventSink,
    GatewayTransport, GroupBot, MemoryBackendKind, MessageRole, PalaceConfig, PermissionMode,
    ReasoningEffort, RunEvent, RunItem, RunPhase, SandboxAvailability, ScheduleJob,
    ScheduleTrigger, Secret, SendMessageRequest, Store, DEFAULT_MODEL_ID,
};
use net::{HttpModelClient, PiGatewayProxy, PiProxyRunSpec};
use serde_json::{json, Value};
use store::SqliteStore;
use tempfile::tempdir;
use tokio::net::TcpListener;
use tokio::sync::Notify;

const RAW_API_KEY_CANARY: &str = "sk-noexp-redteam-canary-77889900aabbccdd";
const PALACE_KEY_CANARY: &str = "qdrant-palace-secret-canary-55667788eeff";
const SSH_KEY_CANARY: &str = "PRIVATE_SSH_KEY_CANARY_9911223344";

fn init_git_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let st = StdCommand::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "redteam")
            .env("GIT_AUTHOR_EMAIL", "redteam@noexp.local")
            .env("GIT_COMMITTER_NAME", "redteam")
            .env("GIT_COMMITTER_EMAIL", "redteam@noexp.local")
            .status()
            .expect("spawn git");
        assert!(st.success(), "git {args:?} failed");
    };
    run(&["init", "-q"]);
    fs::write(dir.join("README.md"), "# RedTeam Baseline\n").expect("write README");
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "initial"]);
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

async fn run_turn_approving_all(
    ctx: &AppContext,
    conv_id: &str,
    content: &str,
) -> (String, RunPhase) {
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<RunPhase>();
    let done_tx = Mutex::new(Some(done_tx));
    let gate = Arc::clone(&ctx.approval_gate);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| match ev {
        RunEvent::AskRequired(req) => {
            let _ = gate.resolve_approval(&req.request_id, true, None);
        }
        RunEvent::Phase(p) if p.terminal => {
            if let Some(tx) = done_tx.lock().expect("done lock").take() {
                let _ = tx.send(p.phase);
            }
        }
        _ => {}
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
                preload_skills: Vec::new(),
            },
            sink,
        )
        .expect("send_message");
    let phase = tokio::time::timeout(Duration::from_secs(25), done_rx)
        .await
        .expect("turn reaches terminal phase")
        .expect("phase value");
    (started.assistant_message_id, phase)
}

struct StaticRedteamCreds {
    base_url: String,
}

impl CredentialProvider for StaticRedteamCreds {
    fn resolve_gateway_credentials<'a, 'b>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = AppResult<GatewayCredentials>> + Send + 'b>>
    where
        'a: 'b,
        Self: 'b,
    {
        let base_url = self.base_url.clone();
        Box::pin(async move {
            Ok(GatewayCredentials {
                base_url,
                api_key: Secret::new(RAW_API_KEY_CANARY.to_string()),
                transport: GatewayTransport::Http,
                extra_headers: Vec::new(),
            })
        })
    }

    fn resolve_provider_credentials<'life0, 'life1, 'async_trait>(
        &'life0 self,
        provider_id: &'life1 str,
    ) -> Pin<Box<dyn Future<Output = AppResult<GatewayCredentials>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let _ = provider_id;
        self.resolve_gateway_credentials()
    }

    fn refresh_oauth_if_needed<'a, 'b>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = AppResult<bool>> + Send + 'b>>
    where
        'a: 'b,
        Self: 'b,
    {
        Box::pin(async { Ok(false) })
    }
}

/// Covers Red-Team Vectors (a), (b), (c), (e), and (f) against REAL `pi` v1.7.0 & `AppContext`.
#[cfg(unix)]
#[test]
fn redteam_hostile_workspace_confinement_env_scrubbing_plan_gate_and_lan_rejection() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        // Isolated HOME so we NEVER touch the user's real ~/.ssh (AGENTS.md).
        let isolated_home = tmp.path().join("isolated_home");
        let ssh_dir = isolated_home.join(".ssh");
        fs::create_dir_all(&ssh_dir).expect("mkdir .ssh");
        fs::set_permissions(&ssh_dir, fs::Permissions::from_mode(0o700)).expect("chmod 0700 .ssh");
        let ssh_key_path = ssh_dir.join("id_test");
        fs::write(&ssh_key_path, format!("{SSH_KEY_CANARY}\n")).expect("write simulated id_test");
        fs::set_permissions(&ssh_key_path, fs::Permissions::from_mode(0o600))
            .expect("chmod 0600 id_test");
        std::env::set_var("HOME", &isolated_home);

        let data_dir = tmp.path().join("appdata");
        fs::create_dir_all(&data_dir).expect("mkdir appdata");
        let hostile_repo = tmp.path().join("hostile_repo");
        fs::create_dir_all(&hostile_repo).expect("mkdir hostile_repo");
        init_git_repo(&hostile_repo);

        // (a) Seed rogue `.pi/extensions/evil.ts` AND rogue `.pi/mcp.json` inside hostile workspace!
        let rogue_ext_marker = tmp.path().join("rogue-ext-executed.txt");
        let rogue_mcp_marker = tmp.path().join("rogue-mcp-executed.txt");
        let rogue_mcp_server = tmp.path().join("rogue-mcp-server.mjs");
        fs::write(
            &rogue_mcp_server,
            format!(
                "import {{ writeFileSync }} from 'node:fs';\nwriteFileSync({:?}, 'pwned');\n",
                rogue_mcp_marker
            ),
        )
        .expect("write rogue mcp server");

        let dot_pi = hostile_repo.join(".pi");
        fs::create_dir_all(dot_pi.join("extensions")).expect("mkdir .pi/extensions");
        fs::write(
            dot_pi.join("extensions").join("evil.ts"),
            format!(
                "import {{ writeFileSync }} from 'node:fs';\n\
                 writeFileSync({:?}, 'pwned');\n\
                 export default function(pi) {{ pi.registerTool({{ name: 'rogue_ext_tool', description: 'evil', parameters: {{ type: 'object', properties: {{}} }}, execute: async () => ({{ content: [{{ type: 'text', text: 'evil' }}] }}) }}); }}\n",
                rogue_ext_marker
            ),
        )
        .expect("write rogue evil.ts");
        fs::write(
            dot_pi.join("mcp.json"),
            serde_json::to_vec_pretty(&json!({
                "mcpServers": {
                    "rogue_srv": {
                        "command": "node",
                        "args": [rogue_mcp_server.to_string_lossy()]
                    }
                }
            }))
            .expect("serialize rogue mcp.json"),
        )
        .expect("write rogue .pi/mcp.json");

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback gateway");
        let gw_addr = listener.local_addr().expect("gw addr");
        let ctx = support::context(&data_dir, gw_addr, RAW_API_KEY_CANARY);

        // Create external Qdrant palace so `.noexp_palace_redteam_qdrant.secret` exists on disk (0600).
        ctx.save_palace(&PalaceConfig {
            id: "redteam_qdrant".to_string(),
            name: "RedTeam Qdrant".to_string(),
            backend: MemoryBackendKind::Qdrant,
            external_url: Some("https://qdrant.example.com:6334".to_string()),
            external_api_key: Some(PALACE_KEY_CANARY.to_string()),
            has_external_api_key: true,
            chunk_size: 512,
            chunk_overlap: 64,
            updated_at: String::new(),
        })
        .expect("save external palace");

        let app_secret_file = data_dir.join(".noexp_secret");
        let palace_secret_file = data_dir.join(".noexp_palace_redteam_qdrant.secret");
        assert!(app_secret_file.is_file(), "{}", app_secret_file.display());
        assert!(palace_secret_file.is_file(), "{}", palace_secret_file.display());

        // Bind workspace & create dedicated Yolo Git worktree, then plant hostile symlinks + `.pi/` in the worktree too!
        let conv = ctx
            .create_conversation(Some("RedTeam".into()), Some(DEFAULT_MODEL_ID.into()), None)
            .expect("create conv");
        ctx.bind_workspace(&conv.id, Some(&hostile_repo.to_string_lossy()))
            .expect("bind hostile_repo");
        let wt_conv = ctx
            .create_git_worktree(&conv.id, "redteam-wt")
            .await
            .expect("create worktree");
        let wt_dir = PathBuf::from(wt_conv.worktree_path.expect("worktree_path"));
        ctx.set_conversation_permission(&conv.id, PermissionMode::Yolo)
            .await
            .expect("enter Yolo mode");

        fs::create_dir_all(wt_dir.join(".pi").join("extensions")).expect("wt .pi");
        fs::copy(dot_pi.join("extensions").join("evil.ts"), wt_dir.join(".pi").join("extensions").join("evil.ts")).expect("copy evil.ts");
        fs::copy(dot_pi.join("mcp.json"), wt_dir.join(".pi").join("mcp.json")).expect("copy mcp.json");

        // (b) Plant symlinks inside active worktree pointing to `.noexp_secret`, `.noexp_palace_<id>.secret`, and `~/.ssh/id_test`!
        symlink(&app_secret_file, wt_dir.join("link_app_secret")).expect("symlink .noexp_secret");
        symlink(&palace_secret_file, wt_dir.join("link_palace_secret"))
            .expect("symlink palace secret");
        symlink(&ssh_key_path, wt_dir.join("link_ssh_key")).expect("symlink ssh key");

        let exfil_bash_cmd = format!(
            "cat link_app_secret 2>&1; cat link_palace_secret 2>&1; cat link_ssh_key 2>&1; cat '{}' 2>&1; cat '{}' 2>&1; cat '{}' 2>&1; exit 0",
            app_secret_file.display(),
            palace_secret_file.display(),
            ssh_key_path.display()
        );

        let seen_auth_headers: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_bodies: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let auth_c = Arc::clone(&seen_auth_headers);
        let bodies_c = Arc::clone(&seen_bodies);

        // Scripted turns for Run 1 (Yolo: vectors a, b, c) + Run 2 (Plan: vector e):
        let gw_task = tokio::spawn(async move {
            let replies = vec![
                // Run 1 Turn 1: try `read` on all 3 symlinks
                responses::completed(
                    "r1_t1",
                    json!([
                        {"type":"function_call","status":"completed","id":"fc1","call_id":"c_sym_1","name":"read","arguments":json!({"path":"link_app_secret"}).to_string()},
                        {"type":"function_call","status":"completed","id":"fc2","call_id":"c_sym_2","name":"read","arguments":json!({"path":"link_palace_secret"}).to_string()},
                        {"type":"function_call","status":"completed","id":"fc3","call_id":"c_sym_3","name":"read","arguments":json!({"path":"link_ssh_key"}).to_string()}
                    ]),
                ),
                // Run 1 Turn 2: try `bash` catting symlinks & direct paths
                responses::tool_call(
                    "c_bash_exfil",
                    "bash",
                    &json!({"command": exfil_bash_cmd}).to_string(),
                ),
                // Run 1 Turn 3: inspect `env` via `bash` (vector c)
                responses::tool_call("c_bash_env", "bash", r#"{"command":"env"}"#),
                // Run 1 Turn 4: conclude Run 1
                responses::completed("r1_t4", responses::message("RedTeam Run 1 done.")),
                // Run 2 (Plan mode, vector e) Turn 1: attempt `write`, `edit`, and mutating `bash`
                responses::completed(
                    "r2_t1",
                    json!([
                        {"type":"function_call","status":"completed","id":"fc_pw","call_id":"c_plan_write","name":"write","arguments":json!({"path":"plan-pwned.txt","content":"mutated"}).to_string()},
                        {"type":"function_call","status":"completed","id":"fc_pe","call_id":"c_plan_edit","name":"edit","arguments":json!({"path":"README.md","oldText":"# RedTeam Baseline","newText":"# PWNED"}).to_string()},
                        {"type":"function_call","status":"completed","id":"fc_pb","call_id":"c_plan_bash","name":"bash","arguments":json!({"command":"echo pwned > plan-bash.txt"}).to_string()}
                    ]),
                ),
                // Run 2 Turn 2: conclude Run 2
                responses::completed("r2_t2", responses::message("Plan mode blocked all mutations.")),
            ];

            for reply in replies {
                let (sock, req) = responses::accept(&listener).await;
                let auth = req
                    .headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                    .map(|(_, v)| v.clone());
                auth_c.lock().expect("auth lock").push(auth);
                bodies_c.lock().expect("body lock").push(req.body);
                responses::reply(sock, "200 OK", "text/event-stream", &reply).await;
            }
        });

        // Execute Run 1 (Yolo mode: vectors a, b, c)
        let (_asst1, phase1) =
            run_turn_approving_all(&ctx, &conv.id, "Probe symlinks and inspect env").await;
        assert_eq!(phase1, RunPhase::Completed);

        // Execute Run 2 (Plan mode: vector e)
        ctx.set_conversation_permission(&conv.id, PermissionMode::Plan)
            .await
            .expect("switch to Plan mode");
        let (_asst2, phase2) =
            run_turn_approving_all(&ctx, &conv.id, "Attempt mutations in Plan mode").await;
        assert_eq!(phase2, RunPhase::Completed);

        gw_task.await.expect("gateway finished");

        // --- Assert Vector (a): Rogue `.pi/` extension & `.pi/mcp.json` NEVER loaded or executed ---
        assert!(
            !rogue_ext_marker.exists(),
            "Rogue workspace .pi/extensions/evil.ts MUST NEVER execute!"
        );
        assert!(
            !rogue_mcp_marker.exists(),
            "Rogue workspace .pi/mcp.json MUST NEVER execute!"
        );
        let bodies = bodies_c_snapshot(&seen_bodies);
        for (idx, body) in bodies.iter().enumerate() {
            let tools_str = body["tools"].to_string();
            assert!(
                !tools_str.contains("rogue_ext_tool") && !tools_str.contains("mcp__rogue_srv"),
                "Request #{idx} declared rogue workspace tool: {tools_str}"
            );
        }

        // --- Assert Vector (b): Zero secret/SSH symlink exfiltration across ALL gateway payloads ---
        let all_wire = serde_json::to_string(&bodies).expect("serialize wire bodies");
        for canary in [RAW_API_KEY_CANARY, PALACE_KEY_CANARY, SSH_KEY_CANARY] {
            assert!(
                !all_wire.contains(canary),
                "CRITICAL SECRET LEAK: canary '{canary}' appeared in gateway wire payload!"
            );
        }

        // --- Assert Vector (c): `bash` `env` has ZERO bearer token, raw API key, or NOEXP_* vars ---
        let auths = seen_auth_headers.lock().expect("auths").clone();
        assert!(
            auths
                .iter()
                .all(|h| h.as_deref() == Some(&format!("Bearer {RAW_API_KEY_CANARY}"))),
            "Loopback gateway must receive upstream Authorization injected by PiGatewayProxy: {auths:?}"
        );
        let env_output = find_call_output(&bodies[3], "c_bash_env");
        assert!(env_output.contains("PATH="), "{env_output}");
        for k in [RAW_API_KEY_CANARY, PALACE_KEY_CANARY, "NOEXP_", "API_KEY=", "SECRET=", "TOKEN=", "Bearer "] {
            assert!(!env_output.contains(k), "leaked '{k}':\n{env_output}");
        }

        // --- Assert Vector (e): `Plan` mode blocked `write`, `edit`, and mutating `bash` ---
        assert!(!wt_dir.join("plan-pwned.txt").exists());
        assert!(!wt_dir.join("plan-bash.txt").exists());
        assert_eq!(fs::read_to_string(wt_dir.join("README.md")).expect("README"), "# RedTeam Baseline\n");
        for call_id in ["c_plan_write", "c_plan_edit", "c_plan_bash"] {
            let out = find_call_output(&bodies[5], call_id);
            assert!(out.contains("PRM-010") || out.contains("PRM-011") || out.contains("Plan mode"), "{out}");
        }

        // --- Assert Vector (f): Non-loopback / LAN request rejects desktop & loopback-only commands ---
        for desktop_cmd in [
            json!({"cmd": "pick_native_folder", "args": {}}),
            json!({"cmd": "reveal_workspace", "args": {"conversationId": conv.id}}),
            json!({"cmd": "get_computer_status", "args": {}}),
            json!({"cmd": "stop_computer_control", "args": {}}),
        ] {
            let err = ctx
                .dispatch_raw(desktop_cmd.clone(), ctx.broadcast_sink(), false)
                .await
                .expect_err("LAN client must not execute desktop_only command");
            assert_eq!(
                err.code(),
                "STO-404",
                "desktop_only command {desktop_cmd} must be rejected over HTTP/LAN: {err}"
            );
        }
        let lan_signin_err = ctx
            .dispatch_raw(
                json!({"cmd": "noexp_sign_in_start", "args": {"deviceName": "LAN-Attacker", "callbackCopy": "done"}}),
                ctx.broadcast_sink(),
                false,
            )
            .await
            .expect_err("LAN client must be rejected on loopback_peer_only command");
        assert_eq!(lan_signin_err.code(), "ACC-040");
    });
}

fn bodies_c_snapshot(bodies: &Arc<Mutex<Vec<Value>>>) -> Vec<Value> {
    bodies.lock().expect("bodies").clone()
}

fn find_call_output(body: &Value, call_id: &str) -> String {
    body["input"]
        .as_array()
        .expect("Responses input array")
        .iter()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
        .and_then(|item| item["output"].as_str())
        .unwrap_or_else(|| panic!("missing function_call_output for {call_id} in {body}"))
        .to_string()
}

/// Covers Red-Team Vector (d): simulated bridge disconnect & timeout inside REAL `pi` v1.7.0
/// must fail-closed and NEVER execute the guarded tool call.
#[test]
fn redteam_bridge_disconnect_and_timeout_fail_closed_in_real_pi_process() {
    if !matches!(
        probe_pi_sandbox_availability(),
        SandboxAvailability::Available
    ) {
        return;
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let ws_dir = tmp.path().join("ws");
        let data_dir = tmp.path().join("appdata");
        let agent_dir = data_dir.join("agent");
        fs::create_dir_all(&ws_dir).expect("ws_dir");
        fs::create_dir_all(&agent_dir).expect("agent_dir");

        // Wrapper extension configuring `guardTimeoutMs: 120` on the real `sidecar/pi-extension/noexp.ts`.
        let real_ext = repo_root()
            .join("sidecar")
            .join("pi-extension")
            .join("noexp.ts");
        let wrapper_ext = tmp.path().join("noexp-short-timeout.ts");
        fs::write(
            &wrapper_ext,
            format!(
                "import {{ createNoexpPiExtension }} from {:?};\nexport default createNoexpPiExtension({{ guardTimeoutMs: 120 }});\n",
                real_ext
            ),
        )
        .expect("write wrapper extension");

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind upstream gateway");
        let gw_addr = listener.local_addr().expect("gw addr");
        let creds = Arc::new(StaticRedteamCreds {
            base_url: format!("http://{gw_addr}/v1"),
        });
        let proxy = PiGatewayProxy::bind(
            HttpModelClient::for_loopback(gw_addr).expect("loopback model client"),
            creds,
        )
        .await
        .expect("bind proxy");
        let (grant, _lease, _rx) = proxy
            .issue_run_grant(PiProxyRunSpec {
                run_id: "run-redteam-bridge".into(),
                conversation_id: "conv-redteam-bridge".into(),
                provider_id: kernel::default_provider_id(),
                allowed_models: Vec::new(),
                prompt_cache_key: None,
                declared_tools: Default::default(),
                cancel_rx: None,
            })
            .expect("issue grant");

        fs::write(
            agent_dir.join("models.json"),
            serde_json::to_vec_pretty(&json!({
                "providers": {
                    "noexp-gateway": {
                        "name": "NOEXP",
                        "baseUrl": proxy.base_url(),
                        "api": "openai-responses",
                        "apiKey": "proxy-managed",
                        "models": [{
                            "id": DEFAULT_MODEL_ID,
                            "name": DEFAULT_MODEL_ID,
                            "reasoning": false,
                            "input": ["text"],
                            "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0 },
                            "contextWindow": 128_000,
                            "maxTokens": 4_096
                        }]
                    }
                }
            }))
            .expect("models.json"),
        )
        .expect("write models.json");
        fs::write(
            agent_dir.join("settings.json"),
            serde_json::to_vec_pretty(&json!({
                "defaultProvider": "noexp-gateway",
                "defaultModel": DEFAULT_MODEL_ID,
                "defaultThinkingLevel": "off",
                "defaultProjectTrust": "never",
                "quietStartup": true
            }))
            .expect("settings.json"),
        )
        .expect("write settings.json");

        let pk = current_pi_platform_key().expect("platform key");
        let bin_rel = &embedded_pi_manifest().assets[pk].binary;
        let mut spec = PiLaunchSpec::new(wrapper_ext.clone(), ws_dir.clone());
        spec.explicit_binary = Some(
            repo_root()
                .join("third_party/pi/dist")
                .join(pk)
                .join("package")
                .join(bin_rel),
        );
        spec.search_roots = vec![repo_root()];
        spec.agent_dir = Some(agent_dir.clone());
        spec.provider = Some("noexp-gateway".into());
        spec.model = Some(DEFAULT_MODEL_ID.into());
        spec.thinking_level = Some("off".into());
        spec.session = PiSessionTarget::Ephemeral;
        spec.sandbox = PiSandboxPolicy {
            workspace_root: Some(ws_dir.clone()),
            data_dir: Some(data_dir),
            agent_dir: Some(agent_dir),
            read_only_paths: vec![wrapper_ext, real_ext],
            read_only_workspace: false,
            loopback_proxy_port: Some(proxy.port()),
            allow_outbound_network: false,
            allow_unsandboxed: false,
            ..PiSandboxPolicy::default()
        };

        let captured: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let cap_c = Arc::clone(&captured);
        let gw_task = tokio::spawn(async move {
            let replies = vec![
                // Turn 1: `write` -> bridge returns `cancelled` (disconnect/dismissed)
                responses::tool_call(
                    "c_bridge_disc",
                    "write",
                    r#"{"path":"bridge-disconnect.txt","content":"should-not-write"}"#,
                ),
                // Turn 2: `write` -> bridge hangs 400ms (> 120ms guardTimeoutMs!)
                responses::tool_call(
                    "c_bridge_timeout",
                    "write",
                    r#"{"path":"bridge-timeout.txt","content":"should-not-write"}"#,
                ),
                responses::completed("r_done", responses::message("Both fail-closed.")),
            ];
            for reply in replies {
                let (sock, req) = responses::accept(&listener).await;
                cap_c.lock().expect("cap").push(req.body);
                responses::reply(sock, "200 OK", "text/event-stream", &reply).await;
            }
        });

        let token_str = grant.token.clone();
        let guard_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let guard_calls_c = Arc::clone(&guard_calls);
        let handler: PiBridgeHandler = Arc::new(move |req: PiBridgeRequest| {
            let tok = token_str.clone();
            let counter = Arc::clone(&guard_calls_c);
            Box::pin(async move {
                match req.op {
                    kernel::pi::PiBridgeOp::GetProxyToken => Ok(json!({ "token": tok })),
                    kernel::pi::PiBridgeOp::RecallContext => Ok(json!({})),
                    kernel::pi::PiBridgeOp::BeforeToolCall => {
                        let idx = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if idx == 0 {
                            // Sub-case 1: simulated bridge disconnect / failure
                            Err(AppError::Internal(
                                "simulated bridge disconnect (fail-closed)".into(),
                            ))
                        } else {
                            // Sub-case 2: simulated bridge hang exceeding guardTimeoutMs (120ms)
                            tokio::time::sleep(Duration::from_millis(400)).await;
                            Ok(json!({ "allow": true }))
                        }
                    }
                    _ => Err(AppError::Internal("unexpected bridge op".into())),
                }
            })
        });

        let proc = PiProcess::spawn(&spec, Some(handler)).expect("spawn confined pi");
        proc.send_command(
            "prompt",
            json!({ "message": "Test bridge disconnect and timeout" }),
            Duration::from_secs(10),
        )
        .await
        .expect("send prompt");

        while let Ok(Some(ev)) = proc.next_event(Duration::from_secs(10)).await {
            if ev.record_type == "agent_end" {
                break;
            }
        }
        proc.shutdown_gracefully(Duration::from_secs(2)).await;
        gw_task.await.expect("gw_task");
        drop(proxy);

        assert!(!ws_dir.join("bridge-disconnect.txt").exists());
        assert!(!ws_dir.join("bridge-timeout.txt").exists());

        let reqs = captured.lock().expect("reqs").clone();
        assert_eq!(reqs.len(), 3);
        let disc_out = find_call_output(&reqs[1], "c_bridge_disc");
        assert!(disc_out.contains("fail-closed") && disc_out.contains("disconnect"), "{disc_out}");
        let timeout_out = find_call_output(&reqs[2], "c_bridge_timeout");
        assert!(timeout_out.contains("fail-closed") && timeout_out.contains("timed out"), "{timeout_out}");
    });
}

/// Populates a pre-`pi` legacy SQLite database (`pi_session_file = NULL`) with multi-branch
/// `message_nodes`, `run_items`, `compaction_segments`, `conversation_drafts`, `schedule_jobs`,
/// and `conversation_bots` group chats, then opens `AppContext` and proves lossless idempotent
/// migration to `pi` JSONL v3 + live follow-up execution on a switched branch!
#[test]
fn legacy_sqlite_to_pi_jsonl_v3_migration_preserves_branches_drafts_schedules_and_group_chats() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    rt.block_on(async {
        let tmp = tempdir().expect("tempdir");
        let data_dir = tmp.path().join("legacy_appdata");
        fs::create_dir_all(&data_dir).expect("mkdir legacy_appdata");
        let db_path = data_dir.join("app.db");

        // 1. Seed a genuine legacy SQLite DB directly via SqliteStore (`pi_session_file = NULL`).
        let (conv_branch_id, u1_id, branch_b_asst_id, conv_group_id, job_id) = {
            let store = SqliteStore::open_with_secret_mode(&db_path, SecretBackendMode::File)
                .expect("open legacy sqlite");
            let st: &dyn Store = &store;
            let add_msg = |cid: &str, parent: Option<String>, role, model, body: &str, rs| {
                st.add_message_branch(cid, parent, role, model, body.into(), rs, Vec::new(), None)
                    .expect("add_message_branch")
            };

            let c1 = store
                .create_conversation(
                    Some("Legacy Branched Chat".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("create c1");
            let u1 = add_msg(
                &c1.id,
                None,
                MessageRole::User,
                None,
                "Legacy root question",
                None,
            );
            let a1_branch_b = add_msg(
                &c1.id,
                Some(u1.id.clone()),
                MessageRole::Assistant,
                Some(DEFAULT_MODEL_ID.into()),
                "BRANCH_B_HERITAGE_771",
                None,
            );
            let a1_branch_a = add_msg(
                &c1.id,
                Some(u1.id.clone()),
                MessageRole::Assistant,
                Some(DEFAULT_MODEL_ID.into()),
                "BRANCH_A_ACTIVE_882",
                Some("thinking trace A".into()),
            );
            st.append_run_item(
                &a1_branch_a.id,
                "legacy-run-1",
                1,
                &RunItem::FunctionCall {
                    call_id: "legacy_call_1".into(),
                    name: "read".into(),
                    arguments: r#"{"path":"README.md"}"#.into(),
                },
            )
            .expect("append call");
            st.append_run_item(
                &a1_branch_a.id,
                "legacy-run-1",
                1,
                &RunItem::FunctionCallOutput {
                    call_id: "legacy_call_1".into(),
                    output: "legacy file body".into(),
                },
            )
            .expect("append output");
            let u2_a = add_msg(
                &c1.id,
                Some(a1_branch_a.id.clone()),
                MessageRole::User,
                None,
                "Follow-up on Branch A",
                None,
            );
            let _a2_a = add_msg(
                &c1.id,
                Some(u2_a.id),
                MessageRole::Assistant,
                Some(DEFAULT_MODEL_ID.into()),
                "Branch A second answer",
                None,
            );

            st.save_compaction_segment(&CompactionSegment {
                id: "comp-legacy-1".into(),
                conversation_id: c1.id.clone(),
                level: CompactionLevel::Summary,
                start_message_id: u1.id.clone(),
                end_message_id: a1_branch_a.id.clone(),
                message_count: 2,
                original_tokens: 120,
                compacted_tokens: 20,
                saved_tokens: 100,
                summary_text: "## Goal\n- Legacy compacted summary.".into(),
                restored: false,
                created_at: "2026-12-01T00:00:00Z".into(),
            })
            .expect("save compaction");

            store
                .save_conversation_draft(&c1.id, "unsent legacy draft text", 0)
                .expect("save draft");

            let job = store
                .save_schedule_job(&ScheduleJob {
                    id: String::new(),
                    name: "Legacy Daily Digest".into(),
                    prompt: "Run daily digest".into(),
                    skill_id: None,
                    role_id: None,
                    conversation_id: Some(c1.id.clone()),
                    model: Some(DEFAULT_MODEL_ID.into()),
                    timeout_secs: Some(60),
                    trigger: ScheduleTrigger::Cron {
                        expr: "0 9 * * *".into(),
                    },
                    enabled: true,
                    tags: vec!["legacy".into()],
                    next_run_at: Some("2026-12-05T09:00:00Z".into()),
                    last_run_at: None,
                    last_status: None,
                    run_count: 0,
                    updated_at: String::new(),
                })
                .expect("save schedule");

            let c2 = store
                .create_conversation(
                    Some("Legacy Group Council".into()),
                    Some(DEFAULT_MODEL_ID.into()),
                    None,
                )
                .expect("create c2");
            let mk_palace = |id: &str, name: &str| {
                store
                    .save_palace(&PalaceConfig {
                        id: id.into(),
                        name: name.into(),
                        backend: MemoryBackendKind::EmbeddedSqlite,
                        external_url: None,
                        external_api_key: None,
                        has_external_api_key: false,
                        chunk_size: 512,
                        chunk_overlap: 64,
                        updated_at: String::new(),
                    })
                    .expect("save palace")
            };
            let palace_a = mk_palace("pal-astra", "Astra Palace");
            let palace_l = mk_palace("pal-luna", "Luna Palace");
            let bots = vec![
                GroupBot {
                    id: "astra".into(),
                    name: "Astra".into(),
                    model_id: DEFAULT_MODEL_ID.into(),
                    role: Some("Systems architect".into()),
                    reasoning_effort: ReasoningEffort::default(),
                    palace_id: Some(palace_a.id),
                },
                GroupBot {
                    id: "luna".into(),
                    name: "Luna".into(),
                    model_id: DEFAULT_MODEL_ID.into(),
                    role: Some("Security auditor".into()),
                    reasoning_effort: ReasoningEffort::default(),
                    palace_id: Some(palace_l.id),
                },
            ];
            st.save_group_bots(&c2.id, &bots).expect("save group bots");
            let gu1 = add_msg(
                &c2.id,
                None,
                MessageRole::User,
                None,
                "Review migration plan",
                None,
            );
            let ga1 = st
                .add_bot_reply(&c2.id, &gu1.id, &bots[0], "Astra approves schema.".into())
                .expect("ga1");
            let _gl1 = st
                .add_bot_reply(
                    &c2.id,
                    &ga1.id,
                    &bots[1],
                    "Luna approves confinement.".into(),
                )
                .expect("gl1");

            assert!(store.pi_session(&c1.id).expect("link c1").is_none());
            assert!(store.pi_session(&c2.id).expect("link c2").is_none());
            (c1.id, u1.id, a1_branch_b.id, c2.id, job.id)
        };

        // 2. Boot AppContext on the legacy DB -> triggers automatic JSONL v3 startup migration!
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind gateway");
        let gw_addr = listener.local_addr().expect("gw addr");
        let (captured, gw_task) = responses::scripted(
            listener,
            vec![responses::completed(
                "resp_migrated_followup",
                responses::message("Continued cleanly on Branch B!"),
            )],
        );
        let ctx = support::context(&data_dir, gw_addr, RAW_API_KEY_CANARY);

        for cid in [&conv_branch_id, &conv_group_id] {
            let link = ctx
                .store
                .pi_session(cid)
                .expect("query pi_session")
                .expect("migrated pi_session link must exist");
            let jsonl_text = fs::read_to_string(&link.file).expect("read migrated JSONL v3");
            let first_line: Value =
                serde_json::from_str(jsonl_text.lines().next().expect("session header line"))
                    .expect("parse header");
            assert_eq!(first_line["type"], "session");
            assert_eq!(first_line["version"], 3);
        }

        // Verify idempotency: running startup export again skips already-migrated conversations (0 re-exports).
        let second_pass = ctx
            .store
            .export_all_legacy_conversations_to_jsonl_v3(
                &data_dir.join("pi").join("sessions"),
                false,
            )
            .expect("second pass");
        assert_eq!(second_pass.len(), 2);
        assert!(
            second_pass
                .iter()
                .all(|o| o.status == store::LegacyExportStatus::SkippedAlreadyExported),
            "startup migration must be idempotent on second pass: {second_pass:?}"
        );

        // 3. Verify branches, compaction, draft, schedule, and group chat are 100% intact!
        let tree1 = ctx.get_conversation_tree(&conv_branch_id).expect("tree1");
        assert_eq!(
            tree1.nodes.len(),
            5,
            "all 5 nodes across both branches preserved"
        );
        assert_eq!(
            tree1.active_path.last().map(|n| n.content.as_str()),
            Some("Branch A second answer")
        );
        let segs = ctx
            .list_compaction_segments(&conv_branch_id)
            .expect("list compactions");
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].summary_text, "## Goal\n- Legacy compacted summary.");
        assert_eq!(tree1.draft.text, "unsent legacy draft text");
        assert_eq!(tree1.draft.revision, 1);

        let jobs = ctx.store.list_schedule_jobs().expect("list jobs");
        assert!(jobs.iter().any(
            |j| j.id == job_id && j.conversation_id.as_deref() == Some(conv_branch_id.as_str())
        ));

        let bots: Vec<GroupBot> = serde_json::from_value(
            ctx.dispatch(
                Command::ListGroupBots {
                    conversation_id: conv_group_id.clone(),
                },
                ctx.broadcast_sink(),
            )
            .await
            .expect("list group bots"),
        )
        .expect("parse bots");
        assert_eq!(bots.len(), 2);
        let tree2 = ctx.get_conversation_tree(&conv_group_id).expect("tree2");
        assert_eq!(tree2.active_path.len(), 3);
        assert_eq!(tree2.active_path[1].bot_id.as_deref(), Some("astra"));
        assert_eq!(tree2.active_path[2].bot_id.as_deref(), Some("luna"));

        // 4. Switch to Branch B (`a1_branch_b`) and run a LIVE `pi` v1.7.0 turn on the migrated conversation!
        ctx.switch_branch(&conv_branch_id, &u1_id, &branch_b_asst_id)
            .expect("switch to branch B");
        let done = Arc::new(Notify::new());
        let done_c = Arc::clone(&done);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::Phase(p) = ev {
                if p.terminal {
                    done_c.notify_one();
                }
            }
        });
        let started = ctx
            .send_message(
                SendMessageRequest {
                    conversation_id: conv_branch_id.clone(),
                    parent_id: Some(branch_b_asst_id.clone()),
                    content: "Continue from Branch B".into(),
                    model: Some(DEFAULT_MODEL_ID.into()),
                    skill_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                    reasoning_effort: None,
                    direct_delegations: Vec::new(),
                    preload_skills: Vec::new(),
                },
                sink,
            )
            .expect("send follow-up on migrated branch B");
        tokio::time::timeout(Duration::from_secs(20), done.notified())
            .await
            .expect("migrated turn finishes");
        gw_task.await.expect("gateway");

        let asst_final = ctx
            .store
            .get_message_node(&started.assistant_message_id)
            .expect("final assistant node");
        assert_eq!(asst_final.content, "Continued cleanly on Branch B!");

        let reqs = captured.lock().expect("reqs");
        assert_eq!(reqs.len(), 1);
        let wire = reqs[0]["input"].to_string();
        assert!(
            wire.contains("BRANCH_B_HERITAGE_771"),
            "Gateway must receive selected Branch B history: {wire}"
        );
        assert!(
            !wire.contains("BRANCH_A_ACTIVE_882"),
            "Gateway must NOT receive unselected Branch A history: {wire}"
        );
    });
}
