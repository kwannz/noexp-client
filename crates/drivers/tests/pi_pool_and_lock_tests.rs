//! 职责：验证会话级文件锁串行化（`SessionFileLock`）、`PiProcessPool` `<= 4` 硬上限 + LRU 驱逐 + FIFO 背压 + RSS 回收，以及本地真实 `pi` v1.7.0 `--mode rpc` 端到端冒烟测试。
//! 边界与依赖：位于 `crates/drivers/tests`，连接真实子进程与真实本地回环 HTTP 套接字（零 mock）。
//! 核心不变量/约束：并发存活进程数恒 `<= 4`；同一 JSONL 会话锁跨协程与跨 OS 进程互斥（`PI-007`）；真实 `pi` v1.7.0 二进制通过嵌入清单 SHA-256 与 Seatbelt 沙箱双重校验。

#![cfg(unix)]

use std::fs;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::process::Command as StdCommand;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use drivers::pi::{
    probe_pi_sandbox_availability, PiBinaryVerification, PiError, PiLaunchSpec, PiPoolConfig,
    PiProcessPool, PiSessionTarget, SessionFileLock, MAX_PI_POOL_PROCESSES,
};
#[cfg(target_os = "macos")]
use drivers::pi::{PiBridgeHandler, PiSandboxPolicy};
use kernel::pi::sha256_file;
#[cfg(target_os = "macos")]
use kernel::pi::{BeforeToolCallDecision, PiBridgeOp, PiProxyTokenGrant, PiSessionEvent};
use kernel::SandboxAvailability;
#[cfg(target_os = "macos")]
use serde_json::json;
use tempfile::tempdir;
#[cfg(target_os = "macos")]
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(target_os = "macos")]
use tokio::net::TcpListener;

fn make_executable(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write peer");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod 0755");
}

fn pid_alive(pid: u32) -> bool {
    StdCommand::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false)
}

#[tokio::test]
async fn session_file_lock_serializes_in_process_and_cross_process_writers() {
    let dir = tempdir().expect("tempdir");
    let session_file = dir.path().join("sessions").join("conv-serial.jsonl");

    let lock1 = SessionFileLock::try_acquire(&session_file).expect("first lock");
    assert!(lock1.session_path().ends_with("conv-serial.jsonl"));

    // Immediate contention in-process returns PI-007.
    let err = match SessionFileLock::try_acquire(&session_file) {
        Ok(_) => panic!("duplicate try_acquire must fail with PI-007"),
        Err(err) => err,
    };
    let locked_code = PiError::SessionLocked {
        path: session_file.clone(),
        detail: String::new(),
    }
    .code();
    assert_eq!(err.code(), locked_code, "{err}");

    // Cross-process contention: a separate Python child calling flock(LOCK_EX | LOCK_NB) on `.advisory.lock` must also be blocked!
    let adv_lock_path = format!("{}.advisory.lock", lock1.session_path().display());
    let status = StdCommand::new("python3")
        .args([
            "-c",
            "import fcntl, sys; f = open(sys.argv[1], 'r+b'); fcntl.flock(f.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)",
            &adv_lock_path,
        ])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("spawn python flock check");
    assert!(
        !status.success(),
        "external OS process must observe kernel advisory lock held by SessionFileLock"
    );
    drop(lock1);

    // Multi-task serialization check: 6 concurrent writers must never overlap inside critical section.
    let active_in_cs = Arc::new(AtomicUsize::new(0));
    let max_overlap = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..6 {
        let path = session_file.clone();
        let active = Arc::clone(&active_in_cs);
        let max_seen = Arc::clone(&max_overlap);
        handles.push(tokio::spawn(async move {
            let _guard = SessionFileLock::acquire(&path, Duration::from_secs(5))
                .await
                .expect("serialized acquire");
            let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(now_active, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(15)).await;
            active.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for h in handles {
        h.await.expect("join writer");
    }
    assert_eq!(max_overlap.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn warm_pool_enforces_cap_4_backpressure_warm_reuse_lru_eviction_and_rss_recycle() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).expect("ws");
    let ext = dir.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let peer = dir.path().join("pi-pool-peer");
    make_executable(
        &peer,
        r#"#!/usr/bin/env python3
import json, os, sys
while True:
    raw = sys.stdin.buffer.readline()
    if not raw:
        break
    req = json.loads(raw.decode("utf-8"))
    out = {"id": req.get("id"), "type": "response", "command": req.get("type"), "success": True, "data": {"pid": os.getpid()}}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&peer).unwrap();

    let make_spec = |conv: &str| {
        let mut s = PiLaunchSpec::new(ext.clone(), ws.clone());
        s.explicit_binary = Some(peer.clone());
        s.verification = PiBinaryVerification::PinnedSha256(sha.clone());
        s.session = PiSessionTarget::Persistent {
            session_file: dir.path().join("sessions").join(format!("{conv}.jsonl")),
            session_dir: Some(dir.path().join("sessions")),
        };
        if !matches!(
            probe_pi_sandbox_availability(),
            SandboxAvailability::Available
        ) {
            s.sandbox.allow_unsandboxed = true;
        }
        s
    };

    // Requesting `max_processes: 99` MUST still clamp to architectural `MAX_PI_POOL_PROCESSES == 4`.
    let pool = PiProcessPool::new(PiPoolConfig {
        max_processes: 99,
        max_waiters: 1,
        acquire_timeout: Duration::from_millis(350),
        session_lock_timeout: Duration::from_secs(5),
        idle_rss_soft_cap_bytes: 512 * 1024 * 1024,
        shutdown_grace: Duration::from_millis(200),
    });
    assert_eq!(pool.telemetry().max_processes, MAX_PI_POOL_PROCESSES);

    let l1 = pool.acquire("s1", make_spec("s1"), None).await.unwrap();
    let l2 = pool.acquire("s2", make_spec("s2"), None).await.unwrap();
    let l3 = pool.acquire("s3", make_spec("s3"), None).await.unwrap();
    let l4 = pool.acquire("s4", make_spec("s4"), None).await.unwrap();
    assert!(!l1.reused_warm());
    let pid1 = l1.process().pid().expect("pid1");

    let snap_full = pool.telemetry();
    assert_eq!(snap_full.active_leases, 4);
    assert_eq!(snap_full.live_processes, 4);
    assert!(
        snap_full
            .rss_bytes_by_session
            .get("s1")
            .copied()
            .unwrap_or(0)
            > 0,
        "RSS telemetry must record live resident bytes on Unix: {snap_full:?}"
    );

    // 5th caller enters FIFO backpressure queue; 6th caller exceeds `max_waiters: 1` and fails immediately with PI-008.
    let pool_w5 = pool.clone();
    let spec_s5 = make_spec("s5");
    let waiter5 = tokio::spawn(async move { pool_w5.acquire("s5", spec_s5, None).await });
    while pool.telemetry().waiting_callers == 0 {
        tokio::task::yield_now().await;
    }
    assert!(pool.telemetry().live_processes <= 4);

    let overflow_err = match pool.acquire("s6", make_spec("s6"), None).await {
        Ok(_) => panic!("backpressure queue overflow must fail with PI-008"),
        Err(err) => err,
    };
    assert_eq!(
        overflow_err.code(),
        PiError::PoolExhausted {
            detail: String::new()
        }
        .code()
    );

    // Release l1..l4 in order s1, s2, s3, s4 -> waiter5 immediately wakes, LRU-evicts s1, and spawns s5 while keeping live <= 4!
    l1.release().await;
    let l5 = waiter5.await.expect("join waiter5").expect("s5 acquired");
    l2.release().await;
    l3.release().await;
    l4.release().await;

    let snap_after_s5 = pool.telemetry();
    assert_eq!(snap_after_s5.live_processes, 4);
    assert!(snap_after_s5.lru_evictions >= 1, "{snap_after_s5:?}");
    l5.release().await;

    // Warm hit on `s4` (still in idle LRU) must reuse existing PID without spawning!
    let pid4_res = pool.acquire("s4", make_spec("s4"), None).await.unwrap();
    assert!(pid4_res.reused_warm());
    let state4 = pid4_res
        .process()
        .get_state(Duration::from_secs(3))
        .await
        .expect("warm rpc");
    assert!(state4["pid"].as_u64().unwrap_or(0) > 0);
    pid4_res.release().await;
    assert!(pool.telemetry().warm_hits >= 1);

    // Evicted s1 PID must be terminated.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while pid_alive(pid1) && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!pid_alive(pid1), "LRU-evicted process {pid1} must exit");

    pool.shutdown().await;
    assert_eq!(pool.telemetry().live_processes, 0);

    // RSS soft-cap recycle check: setting `idle_rss_soft_cap_bytes: 1` must recycle on release instead of parking idle.
    let rss_pool = PiProcessPool::new(PiPoolConfig {
        max_processes: 2,
        idle_rss_soft_cap_bytes: 1,
        ..PiPoolConfig::default()
    });
    let lease = rss_pool
        .acquire("rss-conv", make_spec("rss-conv"), None)
        .await
        .unwrap();
    lease.release().await;
    let rss_snap = rss_pool.telemetry();
    assert_eq!(rss_snap.idle_processes, 0);
    assert_eq!(rss_snap.rss_evictions, 1);
    rss_pool.shutdown().await;
}

#[tokio::test]
async fn cancelled_inflight_acquire_never_leaks_reserved_active_or_orphan_processes() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).expect("ws");
    let ext = dir.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    // Slow-exiting peer ignores stdin EOF for 300ms so `shutdown_gracefully` inside LRU eviction
    // and `read_rss_bytes` inside cold spawn create real multi-millisecond `.await` windows.
    let slow_peer = dir.path().join("pi-cancel-race-peer");
    make_executable(
        &slow_peer,
        r#"#!/usr/bin/env python3
import json, os, sys, time
while True:
    raw = sys.stdin.buffer.readline()
    if not raw:
        time.sleep(0.25)
        break
    req = json.loads(raw.decode("utf-8"))
    out = {"id": req.get("id"), "type": "response", "command": req.get("type"), "success": True, "data": {"pid": os.getpid()}}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&slow_peer).unwrap();

    let make_spec = |conv: &str| {
        let mut s = PiLaunchSpec::new(ext.clone(), ws.clone());
        s.explicit_binary = Some(slow_peer.clone());
        s.verification = PiBinaryVerification::PinnedSha256(sha.clone());
        s.session = PiSessionTarget::Persistent {
            session_file: dir.path().join("sessions").join(format!("{conv}.jsonl")),
            session_dir: Some(dir.path().join("sessions")),
        };
        if !matches!(
            probe_pi_sandbox_availability(),
            SandboxAvailability::Available
        ) {
            s.sandbox.allow_unsandboxed = true;
        }
        s
    };

    let pool = PiProcessPool::new(PiPoolConfig {
        max_processes: 1,
        max_waiters: 8,
        acquire_timeout: Duration::from_secs(5),
        session_lock_timeout: Duration::from_secs(5),
        idle_rss_soft_cap_bytes: 512 * 1024 * 1024,
        shutdown_grace: Duration::from_millis(200),
    });

    // Seed 1 warm idle entry so the next cold `acquire` enters `shutdown_gracefully().await` while `reserved_active == 1`.
    let warm_seed = pool.acquire("seed", make_spec("seed"), None).await.unwrap();
    let seed_pid = warm_seed.process().pid().expect("seed pid");
    warm_seed.release().await;
    assert_eq!(pool.telemetry().idle_processes, 1);
    assert_eq!(pool.telemetry().active_leases, 0);

    // Deterministically cancel an in-flight `acquire` across varying sub-windows (eviction `.await` and RSS `.await`).
    for delay_ms in [1_u64, 5, 15, 30] {
        let key = format!("cancel-{delay_ms}");
        let fut = pool.acquire(&key, make_spec(&key), None);
        if let Ok(Ok(unexpected_lease)) =
            tokio::time::timeout(Duration::from_millis(delay_ms), fut).await
        {
            unexpected_lease.release().await;
        }
        assert_eq!(
            pool.telemetry().active_leases,
            0,
            "cancelling acquire at {delay_ms}ms leaked reserved_active: {:?}",
            pool.telemetry()
        );
    }

    // Evicted seed process must have exited despite mid-eviction cancellation!
    let wait_until = tokio::time::Instant::now() + Duration::from_secs(2);
    while pid_alive(seed_pid) && tokio::time::Instant::now() < wait_until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !pid_alive(seed_pid),
        "evicted seed pid {seed_pid} must not survive cancelled acquire"
    );

    // Pool must remain 100% healthy and able to park + warm-reuse after cancellations!
    let fresh = pool
        .acquire("healthy", make_spec("healthy"), None)
        .await
        .unwrap();
    fresh.release().await;
    assert_eq!(pool.telemetry().idle_processes, 1);
    let reused = pool
        .acquire("healthy", make_spec("healthy"), None)
        .await
        .unwrap();
    assert!(
        reused.reused_warm(),
        "warm hit must still work after cancelled acquires"
    );
    reused.release().await;

    pool.shutdown().await;
    assert_eq!(pool.telemetry().active_leases, 0);
    assert_eq!(pool.telemetry().live_processes, 0);
}

#[cfg(target_os = "macos")]
fn locate_local_real_pi_binary() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from(
            "/Users/leon/Desktop/noexp-client-src-2026-12-03/.claude/worktrees/pi-core/third_party/pi/dist/darwin-arm64/package/pi",
        ),
        PathBuf::from(".claude/worktrees/pi-core/third_party/pi/dist/darwin-arm64/package/pi"),
        PathBuf::from("third_party/pi/dist/darwin-arm64/package/pi"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn real_pi_v1_7_0_rpc_roundtrip_with_embedded_manifest_sha256_and_sandbox() {
    let Some(real_pi) = locate_local_real_pi_binary() else {
        return;
    };

    let root = tempdir().expect("tempdir");
    let data_dir = root.path().join("data");
    let agent_dir = data_dir.join("pi").join("agent");
    let sessions_dir = data_dir.join("pi").join("sessions");
    let ws = root.path().join("workspace");
    fs::create_dir_all(&agent_dir).unwrap();
    fs::create_dir_all(&sessions_dir).unwrap();
    fs::create_dir_all(&ws).unwrap();

    // Seed secret file inside workspace to prove real `pi` under Seatbelt cannot read it if attempted.
    fs::write(ws.join(".noexp_secret"), "REAL_PI_MUST_NEVER_SEE_THIS").unwrap();
    fs::write(ws.join("hello.txt"), "HELLO_FROM_SANDBOXED_WORKSPACE\n").unwrap();

    // Bind a real local loopback HTTP server acting as the per-run credential proxy.
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let proxy_port = listener.local_addr().unwrap().port();
    let seen_bearer = Arc::new(tokio::sync::Mutex::new(String::new()));
    let seen_bearer_srv = Arc::clone(&seen_bearer);

    let proxy_task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept pi request");
        let mut raw_req = Vec::with_capacity(16 * 1024);
        let mut chunk = [0_u8; 4096];
        let mut expected_total: Option<usize> = None;
        loop {
            let n = stream.read(&mut chunk).await.expect("read http");
            if n == 0 {
                break;
            }
            raw_req.extend_from_slice(&chunk[..n]);
            if expected_total.is_none() {
                if let Some(hdr_end) = raw_req.windows(4).position(|w| w == b"\r\n\r\n") {
                    let hdr_str = String::from_utf8_lossy(&raw_req[..hdr_end]);
                    let mut content_len = 0_usize;
                    for line in hdr_str.lines() {
                        let lower = line.to_ascii_lowercase();
                        if lower.starts_with("authorization:") {
                            *seen_bearer_srv.lock().await = line.trim().to_string();
                        } else if let Some(rest) = lower.strip_prefix("content-length:") {
                            content_len = rest.trim().parse().unwrap_or(0);
                        }
                    }
                    expected_total = Some(hdr_end + 4 + content_len);
                }
            }
            if let Some(total) = expected_total {
                if raw_req.len() >= total {
                    break;
                }
            }
        }
        let sse_body = concat!(
            "event: response.created\n",
            "data: {\"type\":\"response.created\",\"sequence_number\":1,\"response\":{\"id\":\"resp-real-1\",\"object\":\"response\",\"status\":\"in_progress\",\"output\":[]}}\n\n",
            "event: response.output_item.added\n",
            "data: {\"type\":\"response.output_item.added\",\"sequence_number\":2,\"output_index\":0,\"item\":{\"id\":\"msg-1\",\"type\":\"message\",\"status\":\"in_progress\",\"role\":\"assistant\",\"content\":[]}}\n\n",
            "event: response.content_part.added\n",
            "data: {\"type\":\"response.content_part.added\",\"sequence_number\":3,\"item_id\":\"msg-1\",\"output_index\":0,\"content_index\":0,\"part\":{\"type\":\"output_text\",\"text\":\"\",\"annotations\":[]}}\n\n",
            "event: response.output_text.delta\n",
            "data: {\"type\":\"response.output_text.delta\",\"sequence_number\":4,\"item_id\":\"msg-1\",\"output_index\":0,\"content_index\":0,\"delta\":\"REAL_PI_OK\"}\n\n",
            "event: response.output_text.done\n",
            "data: {\"type\":\"response.output_text.done\",\"sequence_number\":5,\"item_id\":\"msg-1\",\"output_index\":0,\"content_index\":0,\"text\":\"REAL_PI_OK\"}\n\n",
            "event: response.content_part.done\n",
            "data: {\"type\":\"response.content_part.done\",\"sequence_number\":6,\"item_id\":\"msg-1\",\"output_index\":0,\"content_index\":0,\"part\":{\"type\":\"output_text\",\"text\":\"REAL_PI_OK\",\"annotations\":[]}}\n\n",
            "event: response.output_item.done\n",
            "data: {\"type\":\"response.output_item.done\",\"sequence_number\":7,\"output_index\":0,\"item\":{\"id\":\"msg-1\",\"type\":\"message\",\"status\":\"completed\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"REAL_PI_OK\",\"annotations\":[]}]}}\n\n",
            "event: response.completed\n",
            "data: {\"type\":\"response.completed\",\"sequence_number\":8,\"response\":{\"id\":\"resp-real-1\",\"object\":\"response\",\"status\":\"completed\",\"output\":[{\"id\":\"msg-1\",\"type\":\"message\",\"status\":\"completed\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"REAL_PI_OK\",\"annotations\":[]}]}],\"usage\":{\"input_tokens\":12,\"output_tokens\":4,\"total_tokens\":16,\"input_tokens_details\":{\"cached_tokens\":0},\"output_tokens_details\":{\"reasoning_tokens\":0}}}}\n\n"
        );
        let http_resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            sse_body.len(),
            sse_body
        );
        stream.write_all(http_resp.as_bytes()).await.unwrap();
        stream.shutdown().await.unwrap();
    });

    fs::write(
        agent_dir.join("models.json"),
        serde_json::to_vec_pretty(&json!({
            "providers": {
                "noexp": {
                    "baseUrl": format!("http://127.0.0.1:{proxy_port}/v1"),
                    "api": "openai-responses",
                    "apiKey": "closure-managed",
                    "models": [{
                        "id": "gpt-5.4",
                        "name": "GPT-5.4",
                        "reasoning": false,
                        "input": ["text"],
                        "contextWindow": 128000,
                        "maxTokens": 4096
                    }]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let ext_dir = data_dir.join("pi").join("extension");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("tools.ts"),
        "export const BRIDGE_PREFIX = \"__noexp_bridge_v1__:\";\n",
    )
    .unwrap();
    let ext_path = ext_dir.join("noexp.ts");
    fs::write(
        &ext_path,
        r#"import { BRIDGE_PREFIX } from "./tools.ts";
export default function (pi: any) {
  let runToken: string | null = null;
  pi.on("before_agent_start", async (_ev: any, ctx: any) => {
    const raw = await ctx.ui.editor(`${BRIDGE_PREFIX}get_proxy_token`, "{}");
    const parsed = JSON.parse(raw || "{}");
    runToken = parsed.token ?? null;
  });
  pi.on("before_provider_headers", (event: any) => {
    if (!runToken) throw new Error("missing closure token");
    event.headers["Authorization"] = null;
    event.headers["authorization"] = `Bearer ${runToken}`;
  });
  pi.on("agent_settled", () => {
    runToken = null;
  });
  pi.on("tool_call", async (event: any, ctx: any) => {
    const raw = await ctx.ui.editor("__noexp_bridge_v1__:before_tool_call", JSON.stringify({
      kind: "tool_call",
      toolName: event.toolName,
      input: event.input ?? {},
    }));
    const dec = JSON.parse(raw || "{}");
    if (dec.allow !== true) {
      return { block: true, reason: dec.reason || "denied" };
    }
  });
}
"#,
    )
    .unwrap();

    let session_file = sessions_dir.join("real-smoke.jsonl");
    let mut spec = PiLaunchSpec::new(ext_path, ws.clone());
    spec.explicit_binary = Some(real_pi);
    spec.verification = PiBinaryVerification::EmbeddedManifest;
    spec.agent_dir = Some(agent_dir.clone());
    spec.provider = Some("noexp".to_string());
    spec.model = Some("gpt-5.4".to_string());
    spec.session = PiSessionTarget::Persistent {
        session_file: session_file.clone(),
        session_dir: Some(sessions_dir),
    };
    spec.sandbox = PiSandboxPolicy {
        workspace_root: Some(ws),
        data_dir: Some(data_dir),
        default_data_dir: None,
        agent_dir: Some(agent_dir),
        session_file: Some(session_file.clone()),
        read_only_paths: Vec::new(),
        read_only_workspace: true,
        loopback_proxy_port: Some(proxy_port),
        proxy_uds_path: None,
        allow_outbound_network: false,
        allow_unsandboxed: false,
        hook_active: false,
    };

    let bridge: PiBridgeHandler = Arc::new(move |req| {
        Box::pin(async move {
            match req.op {
                PiBridgeOp::GetProxyToken => Ok(serde_json::to_value(PiProxyTokenGrant {
                    token: "real-pi-closure-bearer-999".to_string(),
                    base_url: format!("http://127.0.0.1:{proxy_port}/v1"),
                    run_id: "smoke-run-1".to_string(),
                })
                .unwrap()),
                _ => Ok(serde_json::to_value(BeforeToolCallDecision::default()).unwrap()),
            }
        })
    });

    let pool = PiProcessPool::new(PiPoolConfig::default());
    let lease = pool
        .acquire("real-smoke", spec, Some(bridge))
        .await
        .expect("spawn verified real pi v1.7.0");
    assert!(lease.process().is_sandboxed());
    assert_eq!(lease.process().verified_binary().version, "1.7.0");

    lease
        .process()
        .set_auto_retry(false, Duration::from_secs(5))
        .await
        .expect("set_auto_retry(false)");
    lease
        .process()
        .set_auto_compaction(false, Duration::from_secs(5))
        .await
        .expect("set_auto_compaction(false)");
    let state = lease
        .process()
        .get_state(Duration::from_secs(5))
        .await
        .expect("get_state");
    assert_eq!(state["autoCompactionEnabled"], false);

    let prompt_ack = lease
        .process()
        .prompt("Say hi", &[], None, Duration::from_secs(10))
        .await
        .expect("prompt real pi");
    assert_eq!(prompt_ack["disposition"], "started");

    let mut streamed = String::new();
    loop {
        let ev = lease
            .process()
            .next_event(Duration::from_secs(10))
            .await
            .expect("next_event")
            .expect("open");
        match ev.normalized {
            Some(PiSessionEvent::MessageDelta { delta }) => streamed.push_str(&delta),
            Some(PiSessionEvent::AgentSettled) => break,
            _ => {}
        }
    }

    proxy_task.await.expect("proxy completed");
    assert_eq!(streamed, "REAL_PI_OK");
    let got_header = seen_bearer.lock().await.clone();
    assert!(
        got_header.eq_ignore_ascii_case("authorization: Bearer real-pi-closure-bearer-999"),
        "expected closure-injected bearer token, got: {got_header}"
    );
    assert!(
        session_file.is_file(),
        "real pi must persist JSONL v3 session file at {}",
        session_file.display()
    );

    lease.release().await;
    pool.shutdown().await;
}

#[tokio::test]
async fn cancelled_release_never_leaks_active_leases_across_property_interleavings() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let ext = dir.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    // Slow-exiting peer stays alive so `read_rss_bytes().await` (spawning `ps`) and
    // `shutdown_gracefully().await` create multi-millisecond cancellation windows inside `release()`.
    let peer = dir.path().join("pi-release-cancel-peer");
    make_executable(
        &peer,
        "#!/usr/bin/env python3\nimport sys, time\nsys.stdin.buffer.readline()\ntime.sleep(0.2)\n",
    );
    let sha = sha256_file(&peer).unwrap();

    let make_spec = |conv: &str| {
        let mut s = PiLaunchSpec::new(ext.clone(), ws.clone());
        s.explicit_binary = Some(peer.clone());
        s.verification = PiBinaryVerification::PinnedSha256(sha.clone());
        s.session = PiSessionTarget::Persistent {
            session_file: dir.path().join("sessions").join(conv).join("session.jsonl"),
            session_dir: Some(dir.path().join("sessions").join(conv)),
        };
        if !matches!(
            probe_pi_sandbox_availability(),
            SandboxAvailability::Available
        ) {
            s.sandbox.allow_unsandboxed = true;
        }
        s
    };

    let pool = PiProcessPool::new(PiPoolConfig {
        max_processes: 2,
        max_waiters: 8,
        acquire_timeout: Duration::from_millis(500),
        session_lock_timeout: Duration::from_secs(3),
        idle_rss_soft_cap_bytes: 1, // Force `to_shutdown` path too!
        shutdown_grace: Duration::from_millis(180),
    });

    // Deterministic PRNG property interleaving: normal release, drop, and mid-await cancelled release!
    let mut rng: u64 = 0xCA11_CE11_BAAD_F00D;
    let mut next_u64 = || {
        rng = rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    for step in 0..16 {
        let key = format!("rel-prop-{}", step % 3);
        let lease = pool
            .acquire(&key, make_spec(&key), None)
            .await
            .expect("pool slot must remain available without leaked reserved_active");
        match next_u64() % 3 {
            0 => {
                // Cancel `lease.release()` on the very first `.await` (`read_rss_bytes` / `shutdown_gracefully`)!
                let _ = tokio::time::timeout(Duration::from_micros(250), lease.release()).await;
            }
            1 => {
                let _ = tokio::time::timeout(Duration::from_millis(5), lease.release()).await;
            }
            _ => {
                lease.release().await;
            }
        }
        assert_eq!(
            pool.telemetry().active_leases,
            0,
            "step {step}: cancelled release leaked reserved_active: {:?}",
            pool.telemetry()
        );
    }

    pool.shutdown().await;
    assert_eq!(pool.telemetry().live_processes, 0);
}

#[tokio::test]
async fn four_concurrent_parent_turns_delegating_ephemeral_subruns_never_self_deadlock() {
    let dir = tempdir().expect("tempdir");
    let ws = dir.path().join("ws");
    fs::create_dir_all(&ws).unwrap();
    let ext = dir.path().join("noexp-ext");
    fs::write(&ext, "// ext\n").unwrap();

    let peer = dir.path().join("pi-delegate-peer");
    make_executable(
        &peer,
        r#"#!/usr/bin/env python3
import json, os, sys
while True:
    raw = sys.stdin.buffer.readline()
    if not raw:
        break
    req = json.loads(raw.decode("utf-8"))
    out = {"id": req.get("id"), "type": "response", "command": req.get("type"), "success": True, "data": {"pid": os.getpid()}}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#,
    );
    let sha = sha256_file(&peer).unwrap();

    let make_parent_spec = |idx: usize| {
        let mut s = PiLaunchSpec::new(ext.clone(), ws.clone());
        s.explicit_binary = Some(peer.clone());
        s.verification = PiBinaryVerification::PinnedSha256(sha.clone());
        let conv_dir = dir.path().join("sessions").join(format!("parent-{idx}"));
        s.session = PiSessionTarget::Persistent {
            session_file: conv_dir.join("session.jsonl"),
            session_dir: Some(conv_dir),
        };
        if !matches!(
            probe_pi_sandbox_availability(),
            SandboxAvailability::Available
        ) {
            s.sandbox.allow_unsandboxed = true;
        }
        s
    };
    let make_ephemeral_spec = || {
        let mut s = PiLaunchSpec::new(ext.clone(), ws.clone());
        s.explicit_binary = Some(peer.clone());
        s.verification = PiBinaryVerification::PinnedSha256(sha.clone());
        s.session = PiSessionTarget::Ephemeral;
        if !matches!(
            probe_pi_sandbox_availability(),
            SandboxAvailability::Available
        ) {
            s.sandbox.allow_unsandboxed = true;
        }
        s
    };

    let pool = PiProcessPool::new(PiPoolConfig {
        max_processes: MAX_PI_POOL_PROCESSES,
        max_waiters: 16,
        acquire_timeout: Duration::from_millis(500),
        session_lock_timeout: Duration::from_secs(3),
        idle_rss_soft_cap_bytes: 512 * 1024 * 1024,
        shutdown_grace: Duration::from_millis(150),
    });

    // Hold all 4 root conversation slots concurrently.
    let mut parents = Vec::new();
    for i in 0..MAX_PI_POOL_PROCESSES {
        let key = format!("parent-{i}");
        parents.push(pool.acquire(key, make_parent_spec(i), None).await.unwrap());
    }
    assert_eq!(pool.telemetry().active_leases, 4);

    // All 4 parents simultaneously invoke `delegate` (`PiSessionTarget::Ephemeral`) while still holding their root leases!
    let mut sub_handles = Vec::new();
    for i in 0..MAX_PI_POOL_PROCESSES {
        let pool_c = pool.clone();
        let sub_spec = make_ephemeral_spec();
        sub_handles.push(tokio::spawn(async move {
            let sub_lease = pool_c
                .acquire(format!("ephemeral-sub-{i}"), sub_spec, None)
                .await
                .expect("ephemeral delegate sub-run must NOT self-deadlock on 4-slot root pool");
            let st = sub_lease
                .process()
                .get_state(Duration::from_secs(3))
                .await
                .expect("sub rpc");
            let pid = st["pid"].as_u64().expect("sub pid") as u32;
            drop(sub_lease);
            pid
        }));
    }

    let mut sub_pids = Vec::new();
    for h in sub_handles {
        sub_pids.push(h.await.expect("join sub-run"));
    }
    for p in parents {
        p.release().await;
    }

    assert_eq!(pool.telemetry().active_leases, 0);
    assert_eq!(pool.telemetry().idle_processes, 4);
    for pid in sub_pids {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while pid_alive(pid) && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        assert!(
            !pid_alive(pid),
            "ephemeral sub-run pid {pid} must exit on drop"
        );
    }

    pool.shutdown().await;
    assert_eq!(pool.telemetry().live_processes, 0);
}
