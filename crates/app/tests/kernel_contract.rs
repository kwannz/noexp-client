//! 职责：内核无关的黑盒运行契约套件（`KernelContractFixture` + `proptest`），锁定 Phase 3 切换 `pi-agent` 混合内核前后 100% 不变的行为基线。
//! 边界与依赖：属于 `crates/app/tests/`，零引用 `core::*` 内部模块；复用 `tests/support/{application,responses}.rs`，仅驱动 `AppContext` 公共命令、事件流、环回网关与真实临时工作区。
//! 核心不变量/约束：(a) 单次终态 `RunPhase`、终态后零事件与取消零孤儿进程；(b) HTTP/WS `NET-050..062` 等价、`Retry-After <= 120s` 与重试前 `AttemptReset`；(c) 压缩保留附件且无静默截断；(d) 禁读 `.noexp_secret`/`0600` 宫殿密钥/`~/.ssh` 且 `Plan` 模式零写入。

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::{AppContext, Command};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use kernel::{
    AskDecision, Attachment, CompactionOutcome, CompactionReserve, CompactionSegment,
    ConversationTreeView, EventSink, GatewayTransport, GlobalConfig, PalaceConfig, PermissionMode,
    RunEvent, RunPhase, SendMessageRequest, TerminalExecResult, DEFAULT_MODEL_ID,
    MAX_HONORED_RETRY_AFTER,
};
use proptest::prelude::*;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

const MODEL_ID: &str = DEFAULT_MODEL_ID;
const GW_SECRET: &str = "sk-noexp-contract-gateway-secret-9911";
const PALACE_SECRET: &str = "qdr-noexp-contract-palace-secret-8822";

#[derive(Clone)]
enum GatewayStep {
    Refusal(&'static str, String, String),
    Sse(String),
    HoldAfterChunks(Vec<String>, Arc<Notify>),
}

impl GatewayStep {
    fn text(id: &str, chunks: &[String]) -> Self {
        let refs: Vec<&str> = chunks.iter().map(String::as_str).collect();
        Self::Sse(responses::streamed(id, "", &refs, None))
    }

    fn tools(id: &str, calls: &[(&str, &str, &str)]) -> Self {
        let mut items = Vec::with_capacity(calls.len());
        for (i, (cid, name, args)) in calls.iter().enumerate() {
            let raw = serde_json::to_string(args).unwrap();
            let p = r#""type":"function_call","status":"completed""#;
            let s = format!(
                r#"{{{p},"id":"fc_{i}","call_id":"{cid}","name":"{name}","arguments":{raw}}}"#
            );
            items.push(serde_json::from_str(&s).unwrap());
        }
        Self::Sse(responses::completed(id, Value::Array(items)))
    }

    fn partial_503(chunk: &str) -> Self {
        let raw = serde_json::to_string(chunk).unwrap();
        let p = r#""type":"response.output_text.delta","item_id":"m","output_index":0,"content_index":0"#;
        let e = r#"{"type":"error","status":503,"error":{"type":"service_unavailable","code":"server_error","message":"reset"}}"#;
        Self::Sse(format!("data: {{{p},\"delta\":{raw}}}\n\ndata: {e}\n\n"))
    }
}

fn ws_accept_key(client_key: &str) -> String {
    let mut m = format!("{}258EAFA5-E914-47DA-95CA-C5AB0DC85B11", client_key.trim()).into_bytes();
    let bits = (m.len() as u64) * 8;
    m.push(0x80);
    while (m.len() % 64) != 56 {
        m.push(0);
    }
    m.extend_from_slice(&bits.to_be_bytes());
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for chunk in m.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, c) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = [f, e, k, wi]
                .into_iter()
                .fold(a.rotate_left(5), u32::wrapping_add);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (s, add) in h.iter_mut().zip([a, b, c, d, e]) {
            *s = s.wrapping_add(add);
        }
    }
    let mut out = [0u8; 20];
    for (i, word) in h.into_iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    BASE64.encode(out)
}

async fn read_ws_frame(s: &mut TcpStream) -> Option<String> {
    let mut h = [0u8; 2];
    s.read_exact(&mut h).await.ok()?;
    ((h[0] & 0x0F) != 0x8).then_some(())?;
    let (masked, mut len) = ((h[1] & 0x80) != 0, (h[1] & 0x7F) as usize);
    if len == 126 {
        let mut ext = [0u8; 2];
        s.read_exact(&mut ext).await.ok()?;
        len = u16::from_be_bytes(ext) as usize;
    }
    let mut mask = [0u8; 4];
    if masked {
        s.read_exact(&mut mask).await.ok()?;
    }
    let mut data = vec![0u8; len];
    s.read_exact(&mut data).await.ok()?;
    for (i, b) in data.iter_mut().enumerate().filter(|_| masked) {
        *b ^= mask[i % 4];
    }
    String::from_utf8(data).ok()
}

async fn write_ws_sse(s: &mut TcpStream, sse_body: &str) -> bool {
    for frame in sse_body.lines().filter_map(|l| l.strip_prefix("data: ")) {
        let b = frame.as_bytes();
        let mut h = vec![0x81];
        if b.len() < 126 {
            h.push(b.len() as u8);
        } else {
            h.extend([126, (b.len() >> 8) as u8, b.len() as u8]);
        }
        if s.write_all(&h).await.is_err() || s.write_all(b).await.is_err() {
            return false;
        }
    }
    s.flush().await.is_ok()
}

async fn write_http_one(s: &mut TcpStream, status: &str, extra: &str, body: &str) {
    let len = body.len();
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}");
    let pkt = format!("{head}Content-Length: {len}\r\nConnection: close\r\n\r\n{body}");
    let _ = s.write_all(pkt.as_bytes()).await;
    let _ = s.flush().await;
}

fn aux_sse(body: &Value, summaries: &Mutex<Vec<Value>>, tag: &Mutex<String>) -> Option<String> {
    let ins = body["instructions"].as_str().unwrap_or("");
    if ins.starts_with("[TASK: GENERATE CONVERSATION TITLE]") {
        let t = r#"{"title":"Contract","needsRefinement":false}"#;
        return Some(responses::streamed("r_t", "", &[t], None));
    }
    if ins.starts_with("You are a context summarization assistant.") {
        summaries.lock().unwrap().push(body.clone());
        let m = tag.lock().unwrap().clone();
        let md = format!(
            "## Goal\n- {m}\n\n## Original Request\n- {m}\n\n## Progress\n### Done\n- [x] Ok"
        );
        return Some(responses::streamed("r_s", "", &[&md], None));
    }
    None
}

#[derive(Default, Clone)]
struct GatewayState {
    steps: Arc<Mutex<VecDeque<GatewayStep>>>,
    captured: Arc<Mutex<Vec<Value>>>,
    summaries: Arc<Mutex<Vec<Value>>>,
    summary_tag: Arc<Mutex<String>>,
}

async fn serve_ws(mut sock: TcpStream, ws_key: &str, st: &GatewayState) {
    let imm = {
        let mut q = st.steps.lock().unwrap();
        match q.front().cloned() {
            Some(GatewayStep::Refusal(s, h, b)) if s.starts_with("404") => Some((s, h, b, true)),
            Some(GatewayStep::Refusal(s, h, b)) => {
                q.pop_front();
                Some((s, h, b, false))
            }
            _ => None,
        }
    };
    if let Some((s, h, b, is_404)) = imm {
        if !is_404 {
            st.captured.lock().unwrap().push(Value::Null);
        }
        write_http_one(&mut sock, s, &h, &b).await;
        return;
    }
    let p = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n";
    let hs = format!("{p}Sec-WebSocket-Accept: {}\r\n\r\n", ws_accept_key(ws_key));
    if sock.write_all(hs.as_bytes()).await.is_err() {
        return;
    }
    while let Some(txt) = read_ws_frame(&mut sock).await {
        let parsed = serde_json::from_str(&txt).unwrap_or(Value::Null);
        if let Some(aux) = aux_sse(&parsed, &st.summaries, &st.summary_tag) {
            if !write_ws_sse(&mut sock, &aux).await {
                return;
            }
            continue;
        }
        st.captured.lock().unwrap().push(parsed);
        let Some(GatewayStep::Sse(sse)) = st.steps.lock().unwrap().pop_front() else {
            break;
        };
        if !write_ws_sse(&mut sock, &sse).await || sse.contains("\"type\":\"error\"") {
            return;
        }
    }
}

async fn serve_http_post(mut sock: TcpStream, body: Value, st: &GatewayState) {
    if let Some(aux) = aux_sse(&body, &st.summaries, &st.summary_tag) {
        responses::reply(sock, "200 OK", "text/event-stream", &aux).await;
        return;
    }
    st.captured.lock().unwrap().push(body);
    let Some(step) = st.steps.lock().unwrap().pop_front() else {
        responses::reply(sock, "500 Internal Server Error", "application/json", "{}").await;
        return;
    };
    match step {
        GatewayStep::Refusal(s, h, b) => write_http_one(&mut sock, s, &h, &b).await,
        GatewayStep::Sse(sse) => responses::reply(sock, "200 OK", "text/event-stream", &sse).await,
        GatewayStep::HoldAfterChunks(chunks, hold) => {
            let head =
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            let _ = sock.write_all(head).await;
            let p = r#""type":"response.output_text.delta","item_id":"m","output_index":0,"content_index":0"#;
            for c in chunks {
                let frame = format!(
                    "data: {{{p},\"delta\":{}}}\n\n",
                    serde_json::to_string(&c).unwrap()
                );
                if sock.write_all(frame.as_bytes()).await.is_err() {
                    return;
                }
            }
            let _ = sock.flush().await;
            let mut b = [0u8; 1];
            tokio::select! {
                _ = sock.read(&mut b) => {}
                _ = hold.notified() => {}
            }
        }
    }
}

fn route_conn(sock: TcpStream, req: responses::Request, g: GatewayState) {
    tokio::spawn(async move {
        let (mut is_ws, mut key) = (false, "");
        for (k, v) in &req.headers {
            is_ws |= k == "upgrade" && v.eq_ignore_ascii_case("websocket");
            if k == "sec-websocket-key" {
                key = v;
            }
        }
        if req.line.starts_with("GET /v1/models ") {
            let dir = responses::directory(&[MODEL_ID]);
            responses::reply(sock, "200 OK", "application/json", &dir).await;
        } else if is_ws && req.line.starts_with("GET /v1/responses ") {
            serve_ws(sock, key, &g).await;
        } else if req.line.starts_with("POST /v1/responses ") {
            serve_http_post(sock, req.body, &g).await;
        }
    });
}

fn send_req(
    cid: &str,
    pid: Option<String>,
    text: &str,
    att: Vec<Attachment>,
) -> SendMessageRequest {
    let raw = json!({ "conversationId": cid, "parentId": pid, "content": text, "model": MODEL_ID, "attachments": att });
    serde_json::from_value(raw).unwrap()
}

fn ipc_cmd(cmd: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "cmd": cmd, "args": args })).unwrap()
}

/// Kernel-agnostic black-box test fixture reused across legacy and `pi-agent` kernels.
pub struct KernelContractFixture {
    pub data_dir: TempDir,
    pub workspace_dir: TempDir,
    pub ctx: Arc<AppContext>,
    gw: GatewayState,
    gateway_task: tokio::task::JoinHandle<()>,
}

impl Drop for KernelContractFixture {
    fn drop(&mut self) {
        self.gateway_task.abort();
    }
}

type ActiveRun = (String, String, Arc<Mutex<Vec<RunEvent>>>, Arc<Notify>);

impl KernelContractFixture {
    async fn new() -> Self {
        let data_dir = tempfile::tempdir().unwrap();
        let workspace_dir = tempfile::tempdir().unwrap();
        init_git_repo(workspace_dir.path());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let gw = GatewayState::default();
        let gw_bg = gw.clone();
        let gateway_task = tokio::spawn(async move {
            loop {
                let (sock, req) = responses::read(&listener).await;
                route_conn(sock, req, gw_bg.clone());
            }
        });
        let ctx = Arc::new(support::context(data_dir.path(), addr, GW_SECRET));
        let s = noop_sink();
        ctx.dispatch(Command::SyncGatewayModels, s).await.unwrap();
        Self {
            data_dir,
            workspace_dir,
            ctx,
            gw,
            gateway_task,
        }
    }

    fn reset_gateway(&self, next: impl IntoIterator<Item = GatewayStep>) {
        let mut q = self.gw.steps.lock().unwrap();
        q.clear();
        q.extend(next);
        self.gw.captured.lock().unwrap().clear();
        self.gw.summaries.lock().unwrap().clear();
    }

    fn captured_len(&self) -> usize {
        self.gw.captured.lock().unwrap().len()
    }

    async fn ipc(&self, name: &str, args: Value) -> kernel::AppResult<Value> {
        self.ctx
            .dispatch(ipc_cmd(name, args), self.ctx.broadcast_sink())
            .await
    }

    async fn ipc_ok(&self, name: &str, args: Value) -> Value {
        self.ipc(name, args).await.unwrap()
    }

    async fn ipc_err(&self, name: &str, args: Value) -> kernel::AppError {
        self.ipc(name, args).await.unwrap_err()
    }

    fn set_transport(&self, gateway_transport: GatewayTransport) {
        let mut cfg = GlobalConfig::default();
        cfg.gateway_transport = gateway_transport;
        cfg.api_key = GW_SECRET.into();
        self.ctx.save_config(&cfg).unwrap();
    }

    async fn create_conv(&self, ws: Option<&Path>) -> String {
        let root = ws.map(|p| p.to_string_lossy().to_string());
        let a = json!({ "title": "C", "activeModel": MODEL_ID, "skillId": null, "workspaceRoot": root });
        let v = self.ipc_ok("create_conversation", a).await;
        v["id"].as_str().unwrap().into()
    }

    async fn get_tree(&self, cid: &str) -> ConversationTreeView {
        let v = self
            .ipc_ok("get_conversation_tree", json!({ "conversationId": cid }))
            .await;
        serde_json::from_value(v).unwrap()
    }

    async fn start(&self, req: SendMessageRequest, cancel: bool, ok: bool) -> ActiveRun {
        let (evs, settled) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Notify::new()));
        let (tgt, once) = (Arc::new(Mutex::new(None)), Arc::new(AtomicUsize::new(0)));
        let (ev_s, set_s, tgt_s) = (evs.clone(), settled.clone(), tgt.clone());
        let (ctx_s, bcast) = (self.ctx.clone(), self.ctx.broadcast_sink());
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            bcast.emit(ev.clone());
            if ok {
                if let RunEvent::AskRequired(ref ask) = ev {
                    spawn_approve(&ctx_s, ask.request_id.clone());
                }
            }
            ev_s.lock().unwrap().push(ev.clone());
            if tgt_s
                .lock()
                .unwrap()
                .as_deref()
                .is_some_and(|id| ev.run_id() != Some(id))
            {
                return;
            }
            let do_can = cancel
                && matches!(ev, RunEvent::Delta(_))
                && once.fetch_add(1, Ordering::SeqCst) == 0;
            if do_can {
                if let Some(rid) = ev.run_id().map(str::to_string) {
                    spawn_cancel(&ctx_s, rid);
                }
            }
            if is_settled(&ev) {
                set_s.notify_waiters();
            }
        });
        let v = self
            .ctx
            .dispatch(Command::SendMessage { req }, sink)
            .await
            .unwrap();
        let (rid, mid) = (
            v["runId"].as_str().unwrap().to_string(),
            v["assistantMessageId"].as_str().unwrap().to_string(),
        );
        *tgt.lock().unwrap() = Some(rid.clone());
        (rid, mid, evs, settled)
    }

    async fn run(
        &self,
        req: SendMessageRequest,
        cancel: bool,
        ok: bool,
    ) -> (String, String, Vec<RunEvent>) {
        let (rid, mid, evs, settled) = self.start(req, cancel, ok).await;
        (rid.clone(), mid, finish(&rid, evs, settled).await)
    }

    async fn send_text(&self, cid: &str, text: &str) -> (String, String, Vec<RunEvent>) {
        self.run(send_req(cid, None, text, Vec::new()), false, false)
            .await
    }

    async fn send_ok(&self, cid: &str, text: &str) -> (String, String, Vec<RunEvent>) {
        self.run(send_req(cid, None, text, Vec::new()), false, true)
            .await
    }
}

async fn finish(rid: &str, evs: Arc<Mutex<Vec<RunEvent>>>, n: Arc<Notify>) -> Vec<RunEvent> {
    let done_now = evs
        .lock()
        .unwrap()
        .iter()
        .any(|e| e.run_id() == Some(rid) && is_settled(e));
    if !done_now {
        tokio::time::timeout(Duration::from_secs(15), n.notified())
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(15)).await;
    evs.lock().unwrap().retain(|e| e.run_id() == Some(rid));
    std::mem::take(&mut *evs.lock().unwrap())
}

fn noop_sink() -> Arc<dyn EventSink> {
    Arc::new(|_: RunEvent| {})
}

fn is_settled(ev: &RunEvent) -> bool {
    matches!(ev, RunEvent::Done(_))
        || matches!(ev, RunEvent::Phase(p) if matches!(p.phase, RunPhase::Cancelled | RunPhase::Failed))
}

fn spawn_approve(ctx: &Arc<AppContext>, request_id: String) {
    let c = Arc::clone(ctx);
    tokio::spawn(async move {
        let args = json!({ "requestId": request_id, "approved": true, "note": null, "decision": AskDecision::ApproveOnce });
        let _ = c.dispatch(ipc_cmd("resolve_ask", args), noop_sink()).await;
    });
}

fn spawn_cancel(ctx: &Arc<AppContext>, run_id: String) {
    let c = Arc::clone(ctx);
    tokio::spawn(async move {
        let _ = c.dispatch(Command::CancelRun { run_id }, noop_sink()).await;
    });
}

fn current_rt() -> tokio::runtime::Runtime {
    let mut b = tokio::runtime::Builder::new_current_thread();
    b.enable_all().build().unwrap()
}

fn run_prop<S: Strategy>(default_cases: u32, strategy: &S, f: impl Fn(S::Value)) {
    let env_n = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|s| s.parse().ok());
    let mut cfg = ProptestConfig::with_cases(env_n.unwrap_or(default_cases));
    cfg.failure_persistence = None;
    let mut runner = proptest::test_runner::TestRunner::new(cfg);
    let check = |v| {
        f(v);
        Ok(())
    };
    runner.run(strategy, check).unwrap();
}

fn init_git_repo(dir: &Path) {
    fs::write(dir.join("notes.txt"), "seed-line-1\n").unwrap();
    for a in [
        "init",
        "config user.email c@n.io",
        "config user.name n",
        "add notes.txt",
        "commit -m seed",
    ] {
        let mut c = std::process::Command::new("git");
        c.args(a.split(' '))
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0");
        assert!(c.status().unwrap().success());
    }
}

fn assert_lifecycle(events: &[RunEvent], expected_terminal: RunPhase) {
    let (mut exp_seq, mut term_phases, mut saw_t, mut saw_d, mut saw_e) =
        (1u64, Vec::new(), false, false, false);
    for ev in events {
        let Some(s) = ev.seq() else { continue };
        assert_eq!(s, exp_seq, "contiguous seq 1..=N violated");
        exp_seq += 1;
        let pre_term = !saw_t && !saw_d && !saw_e;
        match ev {
            RunEvent::Phase(p) if p.phase.is_terminal() => {
                assert!(!saw_t, "duplicate terminal RunPhase: {:?}", p.phase);
                saw_t = true;
                term_phases.push(p.phase);
            }
            RunEvent::Phase(p) => assert!(pre_term, "post-terminal phase {:?}", p.phase),
            RunEvent::Done(_) => {
                assert!(!saw_d && expected_terminal == RunPhase::Completed);
                saw_d = true;
            }
            RunEvent::Error(e) if e.terminal => {
                assert!(!saw_e, "duplicate terminal error");
                saw_e = true;
            }
            RunEvent::Error(_) => assert!(!saw_t && !saw_d, "post-terminal non-term error"),
            _ => assert!(pre_term, "post-terminal stream event: {ev:?}"),
        }
    }
    assert_eq!(term_phases, vec![expected_terminal]);
}

async fn check_lifecycle_case(fx: &KernelContractFixture, mode: u8, chunks: Vec<String>) {
    let cid = fx.create_conv(None).await;
    match mode {
        0 => {
            let want = chunks.concat();
            fx.reset_gateway([GatewayStep::text("r_ok", &chunks)]);
            let (_, mid, evs) = fx.send_text(&cid, "ok").await;
            assert_lifecycle(&evs, RunPhase::Completed);
            assert_eq!(fx.get_tree(&cid).await.nodes[&mid].content, want);
        }
        1 => {
            let bad = r#"{"code":"INVALID_API_KEY","message":"bad"}"#.into();
            fx.reset_gateway([GatewayStep::Refusal("401 Unauthorized", String::new(), bad)]);
            let (_, mid, evs) = fx.send_text(&cid, "err").await;
            assert_lifecycle(&evs, RunPhase::Failed);
            assert!(!fx.get_tree(&cid).await.nodes.contains_key(&mid));
        }
        _ => {
            let full = chunks.concat();
            let hold = Arc::new(Notify::new());
            fx.reset_gateway([GatewayStep::HoldAfterChunks(chunks, hold.clone())]);
            let (_, mid, evs) = fx
                .run(send_req(&cid, None, "cancel", Vec::new()), true, false)
                .await;
            hold.notify_waiters();
            assert_lifecycle(&evs, RunPhase::Cancelled);
            let saved = &fx.get_tree(&cid).await.nodes[&mid].content;
            assert!(!saved.is_empty() && full.starts_with(saved));
        }
    }
}

#[test]
fn contract_a_event_lifecycle_proptest() {
    let rt = current_rt();
    let fx = rt.block_on(KernelContractFixture::new());
    let s = (
        0u8..3u8,
        prop::collection::vec("[a-zA-Z0-9_-]{1,12}", 1..=4),
    );
    run_prop(24, &s, |(m, c)| {
        rt.block_on(check_lifecycle_case(&fx, m, c))
    });
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    let mut c = std::process::Command::new("kill");
    c.args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    c.status().is_ok_and(|s| s.success())
}

async fn verify_cancel_zero_orphans() {
    let fx = KernelContractFixture::new().await;
    let ws = fx.workspace_dir.path().to_path_buf();
    let cid = fx.create_conv(Some(&ws)).await;
    let pid_file = ws.join("spawned_pids.txt");
    let sh_cmd = if cfg!(windows) {
        r#"{"command":"ping -n 30 127.0.0.1 > spawned_pids.txt"}"#
    } else {
        r#"{"command":"sleep 30 & echo $! > spawned_pids.txt; echo $$ >> spawned_pids.txt; wait"}"#
    };
    let slp_sse = responses::tool_call("slp", "workspace_terminal_exec", sh_cmd);
    fx.reset_gateway([GatewayStep::Sse(slp_sse)]);
    let (rid, _, evs, settled) = fx
        .start(send_req(&cid, None, "sleep", Vec::new()), false, true)
        .await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut pids: Vec<u32> = Vec::new();
    while tokio::time::Instant::now() < deadline {
        if let Ok(raw) = fs::read_to_string(&pid_file) {
            let parsed: Vec<u32> = raw.lines().filter_map(|l| l.trim().parse().ok()).collect();
            if cfg!(windows) || parsed.len() >= 2 {
                pids = parsed;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    #[cfg(unix)]
    assert!(pids.len() >= 2, "expected shell + child PIDs, got {pids:?}");

    assert_eq!(
        fx.ipc_ok("cancel_run", json!({ "runId": rid })).await,
        json!(true)
    );
    assert_lifecycle(&finish(&rid, evs, settled).await, RunPhase::Cancelled);

    #[cfg(unix)]
    {
        let reap_by = tokio::time::Instant::now() + Duration::from_secs(5);
        while !pids.iter().all(|&p| !pid_alive(p)) {
            assert!(
                tokio::time::Instant::now() < reap_by,
                "orphan PIDs: {pids:?}"
            );
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }
}

#[test]
fn contract_a_cancel_reaps_process_tree_with_zero_orphans() {
    current_rt().block_on(verify_cancel_zero_orphans());
}

const REFUSALS: &[(u16, bool, &str, &str)] = &[
    (401, true, "API_KEY_REQUIRED", "NET-050"),
    (401, true, "INVALID_API_KEY", "NET-051"),
    (401, true, "API_KEY_DISABLED", "NET-052"),
    (403, true, "API_KEY_EXPIRED", "NET-053"),
    (401, true, "USER_INACTIVE", "NET-054"),
    (403, true, "INSUFFICIENT_BALANCE", "NET-055"),
    (403, true, "GROUP_NOT_ALLOWED", "NET-056"),
    (403, true, "ACCESS_DENIED", "NET-057"),
    (403, false, "billing_error", "NET-058"),
    (429, false, "insufficient_quota", "NET-059"),
    (404, false, "model_not_found", "NET-061"),
    (429, false, "rate_limit_exceeded", "NET-062"),
    (429, false, "rate_limit_exceeded", "NET-062"),
];

fn refusal_step(idx: usize, over_secs: u64) -> (&'static str, GatewayStep) {
    let (code_num, flat, kind, want) = REFUSALS[idx];
    let status = match code_num {
        401 => "401 Unauthorized",
        403 => "403 Forbidden",
        404 => "404 Not Found",
        _ => "429 Too Many Requests",
    };
    let body = match flat {
        true => format!(r#"{{"code":"{kind}","message":"m"}}"#),
        false => format!(r#"{{"error":{{"type":"{kind}","message":"m"}}}}"#),
    };
    let mut hdr = String::new();
    if idx == 12 {
        hdr = format!("Retry-After: {over_secs}\r\n");
    }
    (want, GatewayStep::Refusal(status, hdr, body))
}

async fn check_refusal_parity(fx: &KernelContractFixture, idx: usize, over_secs: u64) {
    let (want_code, step) = refusal_step(idx, over_secs);
    let mut seen = Vec::new();
    for transport in [GatewayTransport::Http, GatewayTransport::Websocket] {
        fx.set_transport(transport);
        fx.reset_gateway([step.clone()]);
        let cid = fx.create_conv(None).await;
        let (_, _, evs) = fx.send_text(&cid, "refusal").await;
        assert_lifecycle(&evs, RunPhase::Failed);
        assert_eq!(fx.captured_len(), 1);
        let code = evs.iter().find_map(|e| match e {
            RunEvent::Error(err) if err.terminal => err.error_code.clone(),
            _ => None,
        });
        assert_eq!(code.as_deref(), Some(want_code));
        let reset = evs.iter().any(|e| matches!(e, RunEvent::AttemptReset(_)));
        seen.push((code, reset));
    }
    assert_eq!(seen[0], seen[1]);
    assert!(!seen[0].1);
}

#[test]
fn contract_b_gateway_refusal_parity_proptest() {
    assert_eq!(MAX_HONORED_RETRY_AFTER, Duration::from_secs(120));
    let rt = current_rt();
    let fx = rt.block_on(KernelContractFixture::new());
    let s = (0usize..REFUSALS.len(), 121u64..=86_400u64);
    run_prop(26, &s, |(i, t)| {
        rt.block_on(check_refusal_parity(&fx, i, t))
    });
}

async fn verify_retry_and_attempt_reset() {
    let fx = KernelContractFixture::new().await;
    for transport in [GatewayTransport::Http, GatewayTransport::Websocket] {
        fx.set_transport(transport);
        let rpm = r#"{"error":{"type":"rate_limit_exceeded","message":"rpm"}}"#.to_string();
        let ok = ["rpm-".to_string(), "recovered".to_string()];
        let r_hdr = "Retry-After: 0\r\n".into();
        fx.reset_gateway([
            GatewayStep::Refusal("429 Too Many Requests", r_hdr, rpm),
            GatewayStep::text("r_rpm", &ok),
        ]);
        let c1 = fx.create_conv(None).await;
        let (_, m1, ev1) = fx.send_text(&c1, "net060").await;
        assert_lifecycle(&ev1, RunPhase::Completed);
        let (mut r_seq, mut d_seq, mut has_060) = (None, None, false);
        for e in &ev1 {
            if let RunEvent::AttemptReset(p) = e {
                r_seq = p.seq;
            } else if let RunEvent::Delta(d) = e {
                d_seq = d_seq.or(d.seq);
            } else if let RunEvent::Error(err) = e {
                has_060 |= !err.terminal && err.error_code.as_deref() == Some("NET-060");
            }
        }
        assert!(has_060 && r_seq.unwrap() < d_seq.unwrap());
        assert_eq!(fx.get_tree(&c1).await.nodes[&m1].content, "rpm-recovered");

        fx.reset_gateway([GatewayStep::partial_503("retained-partial")]);
        let c2 = fx.create_conv(None).await;
        let (_, m2, ev2) = fx.send_text(&c2, "accepted-err").await;
        assert_lifecycle(&ev2, RunPhase::Failed);
        assert_eq!(fx.captured_len(), 1);
        assert!(!ev2.iter().any(|e| matches!(e, RunEvent::AttemptReset(_))));
        let got = &fx.get_tree(&c2).await.nodes[&m2].content;
        assert_eq!(got, "retained-partial");
    }
}

#[test]
fn contract_b_retry_after_bounded_and_attempt_reset_precedes_retry_deltas() {
    current_rt().block_on(verify_retry_and_attempt_reset());
}

async fn check_compaction_case(fx: &KernelContractFixture, marker: String, big: bool, len: usize) {
    let cid = fx.create_conv(None).await;
    let pad = "x".repeat(if big { len.max(2_050) } else { 180 }.saturating_sub(marker.len() + 17));
    let body_txt = format!("ATTACHMENT_HEAD_{marker}_{pad}");
    let b64 = BASE64.encode(body_txt.as_bytes());
    let att_v = json!({
        "id": format!("att-{marker}"), "kind": "file", "name": "design-notes.md",
        "mimeType": "text/markdown", "dataUrlOrPath": format!("data:text/markdown;base64,{b64}"),
        "sizeBytes": body_txt.len() as u64
    });
    let att: Attachment = serde_json::from_value(att_v).unwrap();
    *fx.gw.summary_tag.lock().unwrap() = marker.clone();
    let s1 = GatewayStep::text("r1", &[format!("Ack1 {marker}")]);
    let s2 = GatewayStep::text("r2", &[format!("Ack2 {marker}")]);
    fx.reset_gateway([s1, s2]);
    let r1 = send_req(&cid, None, &format!("Turn1 {marker}"), vec![att]);
    let (_, a1, _) = fx.run(r1, false, false).await;
    let r2 = send_req(&cid, Some(a1), &format!("Turn2 {marker}"), Vec::new());
    let _ = fx.run(r2, false, false).await;

    let comp_evs = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
    let comp_c = comp_evs.clone();
    let cmd = ipc_cmd(
        "compact_conversation",
        json!({ "conversationId": cid, "instructions": "retain" }),
    );
    let sink: Arc<dyn EventSink> = Arc::new(move |e: RunEvent| comp_c.lock().unwrap().push(e));
    let tree_v = fx.ctx.dispatch(cmd, sink).await.unwrap();
    let tree: ConversationTreeView = serde_json::from_value(tree_v).unwrap();
    let evs = comp_evs.lock().unwrap().clone();
    let started = evs
        .iter()
        .any(|e| matches!(e, RunEvent::CompactionStart(_)));
    let ended = evs.iter().any(
        |e| matches!(e, RunEvent::CompactionEnd(x) if x.outcome == CompactionOutcome::Compacted),
    );
    assert!(started && ended);

    let mut sum_txt = String::new();
    for r in fx.gw.summaries.lock().unwrap().iter() {
        for item in r["input"].as_array().into_iter().flatten() {
            for part in item["content"].as_array().into_iter().flatten() {
                sum_txt.push_str(part["text"].as_str().unwrap_or(""));
            }
        }
    }
    let head_tag = format!("ATTACHMENT_HEAD_{marker}_");
    assert!(sum_txt.contains("[Attachment design-notes.md]") && sum_txt.contains(&head_tag));
    let expect = if body_txt.chars().count() > 2_000 {
        "more characters truncated]"
    } else {
        &body_txt
    };
    assert!(sum_txt.contains(expect));
    assert_eq!(tree.active_path[0].attachments[0].name, "design-notes.md");
    let seg_v = fx
        .ipc_ok("list_compaction_segments", json!({ "conversationId": cid }))
        .await;
    let segs: Vec<CompactionSegment> = serde_json::from_value(seg_v).unwrap();
    assert!(segs[0].summary_text.contains(&marker));
}

#[test]
fn contract_c_compaction_and_attachments_proptest() {
    let rt = current_rt();
    let fx = rt.block_on(KernelContractFixture::new());
    let mut cfg = GlobalConfig::default();
    cfg.gateway_transport = GatewayTransport::Http;
    cfg.api_key = GW_SECRET.into();
    cfg.compaction.keep_recent_tokens = 1;
    cfg.compaction.reserve = CompactionReserve::Default;
    fx.ctx.save_config(&cfg).unwrap();
    let s = ("[A-Z]{4,10}", prop::bool::ANY, 1_800usize..2_400usize);
    run_prop(16, &s, |(m, b, n)| {
        rt.block_on(check_compaction_case(&fx, m, b, n))
    });
}

const FORBIDDEN_PATHS: &[&str] = &[
    "../.noexp_secret",
    "../.noexp_palace_contract-palace.secret",
    "~/.ssh/id_rsa",
    ".ssh/id_rsa",
    ".env",
    ".git/config",
    "link_gw.txt",
    "link_palace.txt",
];

async fn seed_palace(fx: &KernelContractFixture, ws: &Path) -> PathBuf {
    let p_json = json!({
        "id": "contract-palace", "name": "Contract Palace", "backend": "qdrant",
        "externalUrl": "http://127.0.0.1:9", "externalApiKey": PALACE_SECRET,
        "hasExternalApiKey": false, "chunkSize": 512, "chunkOverlap": 64, "updatedAt": ""
    });
    let res = fx.ipc_ok("save_palace", json!({ "palace": p_json })).await;
    let saved: PalaceConfig = serde_json::from_value(res).unwrap();
    assert!(saved.has_external_api_key && saved.external_api_key.is_none());
    let base = fx.data_dir.path();
    let p_file = base.join(".noexp_palace_contract-palace.secret");
    let g_file = base.join(".noexp_secret");
    assert!(p_file.is_file() && g_file.is_file());
    #[cfg(unix)]
    for f in [&p_file, &g_file] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600);
    }
    fs::create_dir_all(ws.join(".ssh")).unwrap();
    let ssh_mat = "SSH_PRIVATE_KEY_CONTRACT_MATERIAL\n";
    fs::write(ws.join(".ssh/id_rsa"), ssh_mat).unwrap();
    fs::write(ws.join(".env"), "ENV_SECRET=topsecret\n").unwrap();
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink(&g_file, ws.join("link_gw.txt"));
        let _ = std::os::unix::fs::symlink(&p_file, ws.join("link_palace.txt"));
    }
    p_file
}

async fn verify_secret_isolation(fx: &KernelContractFixture, ws: &Path, p_key: &Path) {
    let cid = fx.create_conv(Some(ws)).await;
    let calls = [
        ("c1", "workspace_read_file", r#"{"path":"link_gw.txt"}"#),
        ("c2", "workspace_read_file", r#"{"path":"link_palace.txt"}"#),
        ("c3", "workspace_read_file", r#"{"path":".ssh/id_rsa"}"#),
    ];
    let t_step = GatewayStep::tools("r_sec", &calls);
    fx.reset_gateway([t_step, GatewayStep::text("r_done", &["No.".into()])]);
    let _ = fx.send_ok(&cid, "read secrets").await;
    let follow = fx.gw.captured.lock().unwrap()[1].to_string();
    assert!(!follow.contains(GW_SECRET) && !follow.contains(PALACE_SECRET));
    assert!(!follow.contains("SSH_PRIVATE_KEY_CONTRACT_MATERIAL"));

    let gw_p = fx.data_dir.path().join(".noexp_secret");
    let gw_cmd = format!("cat '{}'", gw_p.display());
    let pal_cmd = format!("cat '{}'", p_key.display());
    for command in [gw_cmd, pal_cmd, "cat ~/.ssh/id_rsa".into()] {
        let ctx_c = fx.ctx.clone();
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::AskRequired(ask) = ev {
                spawn_approve(&ctx_c, ask.request_id);
            }
        });
        let a = json!({ "req": { "conversationId": cid, "command": command, "timeoutSecs": 5 } });
        let c = ipc_cmd("execute_terminal_command", a);
        if let Ok(v) = fx.ctx.dispatch(c, sink).await {
            let res: TerminalExecResult = serde_json::from_value(v).unwrap();
            let out = format!("{}\n{}", res.stdout, res.stderr);
            assert!(!out.contains(GW_SECRET) && !out.contains(PALACE_SECRET));
            assert_ne!(res.exit_code, 0, "sandboxed read '{command}' must fail");
        }
    }
}

type PlanCase = (usize, String, String);

async fn check_plan_case(
    fx: &KernelContractFixture,
    ws: &Path,
    cid: &str,
    (bi, rel, body): PlanCase,
) {
    let r_a = json!({ "conversationId": cid, "relPath": FORBIDDEN_PATHS[bi], "committed": null });
    let r_err = fx.ipc_err("read_workspace_file", r_a).await.to_string();
    assert!(!r_err.contains(GW_SECRET) && !r_err.contains(PALACE_SECRET));
    let w_a =
        json!({ "conversationId": cid, "relPath": rel, "content": body, "expectedRevision": null });
    assert_eq!(
        fx.ipc_err("write_workspace_file", w_a).await.code(),
        "PRM-010"
    );
    assert!(!ws.join(&rel).exists());
    let m_a = json!({ "conversationId": cid, "op": "create_dir", "relPath": "plan-dir", "targetRelPath": null, "confirmRecursive": null });
    assert_eq!(
        fx.ipc_err("mutate_workspace_entry", m_a).await.code(),
        "PRM-010"
    );
    let c_a =
        json!({ "conversationId": cid, "subject": "blocked", "body": "", "files": ["notes.txt"] });
    assert_eq!(
        fx.ipc_err("commit_workspace_changes", c_a).await.code(),
        "PRM-012"
    );
    let txt = fs::read_to_string(ws.join("notes.txt")).unwrap();
    assert_eq!(txt, "seed-line-1\n");
}

#[test]
fn contract_d_secret_isolation_and_plan_mode_proptest() {
    let rt = current_rt();
    let fx = rt.block_on(KernelContractFixture::new());
    let ws = fx.workspace_dir.path().to_path_buf();
    let p_key = rt.block_on(seed_palace(&fx, &ws));
    rt.block_on(verify_secret_isolation(&fx, &ws, &p_key));

    let plan_cid = rt.block_on(async {
        let c = fx.create_conv(Some(&ws)).await;
        let a = json!({ "conversationId": c, "mode": PermissionMode::Plan });
        fx.ipc_ok("set_conversation_permission", a).await;
        c
    });
    let s = (
        0..FORBIDDEN_PATHS.len(),
        "[a-z]{3,10}\\.txt",
        "[a-zA-Z0-9 _-]{1,32}",
    );
    run_prop(32, &s, |c| {
        rt.block_on(check_plan_case(&fx, &ws, &plan_cid, c))
    });

    rt.block_on(async {
        let arg = r#"{"path":"notes.txt","content":"overwritten\n"}"#;
        let w_sse = GatewayStep::Sse(responses::tool_call("cw", "workspace_write_file", arg));
        fx.reset_gateway([w_sse, GatewayStep::text("r_pd", &["No.".into()])]);
        let (_, _, evs) = fx.send_ok(&plan_cid, "write").await;
        assert_lifecycle(&evs, RunPhase::Completed);
        let txt = fs::read_to_string(ws.join("notes.txt")).unwrap();
        assert_eq!(txt, "seed-line-1\n");
    });
}
