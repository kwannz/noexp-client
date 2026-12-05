//! 职责：驱动真实子进程中的 SecretStore，导出 OAuth 消费、文件原子提交与崩溃重启的运行轨迹。
//! 边界与依赖：只使用临时 0600 文件和真实进程；网关 grant/consumed 状态是形式模型的环境输入，不代替账户服务测试。
//! 核心不变量：网络发送前消费必须已持久化；实例锁串行 OAuth 是前置，文件锁只保证单次磁盘操作；旧 tmp 不成为凭据。

use kernel::GATEWAY_ORIGIN;
use serde::Serialize;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[path = "support/secret_child.rs"]
mod secret_child;
use secret_child::{ChildStore, Operation};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct TraceSlot {
    tok: u64,
    gen: u64,
    ts: i64,
}
const EMPTY: TraceSlot = TraceSlot {
    tok: 0,
    gen: 0,
    ts: 0,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OAuthTraceState {
    server_grant_gen: u64,
    consumed_tokens: Vec<u64>,
    file_slot: TraceSlot,
    tmp_present: bool,
    mem_loaded: bool,
    mem_slot: TraceSlot,
    rot_phase: &'static str,
    inflight_old_tok: u64,
    inflight_new_tok: u64,
    clock: i64,
    stale_replay_detected: bool,
}
#[derive(Debug, Clone, Serialize)]
struct TraceStep {
    action: &'static str,
    state: OAuthTraceState,
}

fn token_id(value: Option<&str>) -> u64 {
    value
        .map(|value| value.strip_prefix("rt-").unwrap().parse().unwrap())
        .unwrap_or(0)
}
fn observed(response: Value) -> TraceSlot {
    TraceSlot {
        tok: token_id(response["refreshToken"].as_str()),
        gen: response["generation"].as_u64().unwrap(),
        ts: response["updatedAt"].as_i64().unwrap(),
    }
}

struct OAuthHarness {
    db: PathBuf,
    file: PathBuf,
    tmp: PathBuf,
    child: ChildStore,
    server_grant_gen: u64,
    consumed: Vec<u64>,
    mem_loaded: bool,
    mem_slot: TraceSlot,
    rot_phase: &'static str,
    inflight_old_tok: u64,
    inflight_new_tok: u64,
    clock: i64,
    steps: Vec<TraceStep>,
}

impl OAuthHarness {
    fn bootstrap(dir: &Path) -> Self {
        let db = dir.join("state.db");
        let mut child = ChildStore::start(&db);
        let mem_slot = observed(child.call(Operation::SetSignIn("rt-1".into())));
        assert_eq!((mem_slot.tok, mem_slot.gen), (1, 1));
        let mut harness = Self {
            db,
            file: dir.join(".noexp_secret"),
            tmp: dir.join(".noexp_secret.tmp"),
            child,
            server_grant_gen: 1,
            consumed: Vec::new(),
            mem_loaded: true,
            mem_slot,
            rot_phase: "idle",
            inflight_old_tok: 0,
            inflight_new_tok: 0,
            clock: mem_slot.ts,
            steps: Vec::new(),
        };
        harness.record("Init");
        harness
    }

    fn record(&mut self, action: &'static str) {
        let document: Value = serde_json::from_slice(&fs::read(&self.file).unwrap()).unwrap();
        let slot = &document["gateways"][GATEWAY_ORIGIN];
        let file_slot = TraceSlot {
            tok: token_id(slot.pointer("/oauth/refresh_token").and_then(Value::as_str)),
            gen: slot["generation"].as_u64().unwrap(),
            ts: slot["updated_at_ms"].as_i64().unwrap(),
        };
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&self.file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        self.clock = self.clock.max(file_slot.ts).max(self.mem_slot.ts);
        assert!(!self.consumed.contains(&file_slot.tok));
        if self.mem_loaded {
            assert_eq!(self.mem_slot, file_slot);
        }
        self.steps.push(TraceStep {
            action,
            state: OAuthTraceState {
                server_grant_gen: self.server_grant_gen,
                consumed_tokens: self.consumed.clone(),
                file_slot,
                tmp_present: self.tmp.exists(),
                mem_loaded: self.mem_loaded,
                mem_slot: self.mem_slot,
                rot_phase: self.rot_phase,
                inflight_old_tok: self.inflight_old_tok,
                inflight_new_tok: self.inflight_new_tok,
                clock: self.clock,
                stale_replay_detected: false,
            },
        });
    }

    fn begin_refresh_read(&mut self) {
        self.mem_slot = observed(self.child.call(Operation::Read));
        self.inflight_old_tok = self.mem_slot.tok;
        assert!(self.inflight_old_tok > 0);
        self.rot_phase = "read_saved";
        self.record("BeginRefreshRead");
    }
    fn consume_local_before_send(&mut self) {
        self.mem_slot = observed(self.child.call(Operation::Clear(false)));
        assert_eq!(self.mem_slot.tok, 0);
        self.rot_phase = "cleared_before_send";
        self.record("ConsumeLocalBeforeSend");
    }
    fn network_fail_before_send(&mut self) {
        self.mem_slot = observed(self.child.call(Operation::SetSignIn(format!(
            "rt-{}",
            self.inflight_old_tok
        ))));
        self.inflight_old_tok = 0;
        self.rot_phase = "idle";
        self.record("NetworkFailBeforeSend");
    }
    fn send_refresh_to_gateway(&mut self) {
        // External protocol input: AccountService network behavior has its own real HTTP tests.
        assert!(!self.consumed.contains(&self.inflight_old_tok));
        self.consumed.push(self.inflight_old_tok);
        self.server_grant_gen += 1;
        self.inflight_new_tok = self.server_grant_gen;
        self.rot_phase = "received_new";
        self.record("SendRefreshToGateway");
    }
    fn save_renewed_token(&mut self) {
        self.mem_slot = observed(self.child.call(Operation::SetSignIn(format!(
            "rt-{}",
            self.inflight_new_tok
        ))));
        self.inflight_old_tok = 0;
        self.inflight_new_tok = 0;
        self.rot_phase = "idle";
        self.record("SaveRenewedToken");
    }
    fn create_stale_tmp(&mut self) {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&self.tmp).unwrap();
        file.write_all(br#"{"v":1,"uncommitted_refresh":"rt-1"}"#)
            .unwrap();
        file.sync_all().unwrap();
        self.clock += 1;
        self.record("CreateStaleTemp");
    }
    fn crash_and_restart(&mut self) {
        self.child.crash();
        self.child = ChildStore::start(&self.db);
        self.mem_loaded = false;
        self.mem_slot = EMPTY;
        self.rot_phase = "idle";
        self.inflight_old_tok = 0;
        self.inflight_new_tok = 0;
        self.clock += 1;
        self.record("CrashAndRestart");
    }
    fn reload_store(&mut self) {
        self.mem_slot = observed(self.child.call(Operation::Read));
        self.mem_loaded = true;
        self.record("ReloadStore");
    }
}

fn trace_dir() -> (Option<tempfile::TempDir>, PathBuf) {
    if let Some(dir) = std::env::var_os("NOEXP_FORMAL_TRACE_DIR") {
        let path = PathBuf::from(dir);
        fs::create_dir_all(&path).unwrap();
        (None, path)
    } else {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_owned();
        (Some(directory), path)
    }
}
fn write_trace(directory: &Path, name: &str, steps: &[TraceStep]) {
    let document = json!({"protocol": "OAuthRefreshAndKeychain", "scenario": name,
        "constants": {"MaxRotations": 3}, "steps": steps});
    fs::write(
        directory.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&document).unwrap(),
    )
    .unwrap();
}

#[test]
fn export_oauth_refresh_and_atomic_file_runtime_traces() {
    let (_guard, out) = trace_dir();
    {
        let dir = tempfile::tempdir().unwrap();
        let mut h = OAuthHarness::bootstrap(dir.path());
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.network_fail_before_send();
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.send_refresh_to_gateway();
        h.save_renewed_token();
        assert_eq!(h.mem_slot.tok, 2);
        write_trace(&out, "oauth_rotation_normal_and_presend_fail", &h.steps);
    }
    {
        let dir = tempfile::tempdir().unwrap();
        let mut h = OAuthHarness::bootstrap(dir.path());
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.send_refresh_to_gateway();
        h.save_renewed_token();
        h.create_stale_tmp();
        h.crash_and_restart();
        h.reload_store();
        assert_eq!(h.mem_slot.tok, 2);
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.send_refresh_to_gateway();
        h.save_renewed_token();
        assert_eq!(h.mem_slot.tok, 3);
        assert!(!h.tmp.exists());
        write_trace(
            &out,
            "oauth_atomic_file_ignores_uncommitted_temp_on_restart",
            &h.steps,
        );
    }
    {
        let dir = tempfile::tempdir().unwrap();
        let mut h = OAuthHarness::bootstrap(dir.path());
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.send_refresh_to_gateway();
        h.create_stale_tmp();
        h.crash_and_restart();
        h.reload_store();
        assert_eq!(h.mem_slot.tok, 0);
        write_trace(
            &out,
            "oauth_crash_mid_rotation_never_replays_consumed_token",
            &h.steps,
        );
    }
    {
        let dir = tempfile::tempdir().unwrap();
        let mut h = OAuthHarness::bootstrap(dir.path());
        h.begin_refresh_read();
        h.crash_and_restart();
        h.reload_store();
        assert_eq!(h.mem_slot.tok, 1);
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.crash_and_restart();
        h.reload_store();
        assert_eq!(h.mem_slot.tok, 0);
        write_trace(&out, "oauth_crash_before_and_after_local_consume", &h.steps);
    }
}

#[test]
fn secret_file_lock_serializes_real_processes_and_stale_process_cannot_revive_oauth() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    let mut first = ChildStore::start(&db);
    first.call(Operation::SetSignIn("rt-1".into()));
    let mut second = ChildStore::start(&db);
    second.call(Operation::Clear(false));
    let result = first.call(Operation::SetKey("new-key".into()));
    assert!(result["refreshToken"].is_null());
    assert!(first.call(Operation::EnsureDevice)["refreshToken"].is_null());

    let lock_path = dir.path().join(".noexp_secret.lock");
    let mut lock_options = OpenOptions::new();
    lock_options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false);
    #[cfg(unix)]
    lock_options.mode(0o600);
    let lock = lock_options.open(lock_path).unwrap();
    lock.lock().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let result = second.call(Operation::SetKey("after-unlock".into()));
        sender.send(result).unwrap();
    });
    assert!(
        matches!(
            receiver.recv_timeout(std::time::Duration::from_millis(150)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ),
        "a second process must wait for the actual file lock"
    );
    drop(lock);
    assert_eq!(
        receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()["apiKey"],
        "after-unlock"
    );
    writer.join().unwrap();
}

#[test]
fn secret_atomic_replacement_stays_complete_during_real_process_writes_and_crash() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("state.db");
    let file = directory.path().join(".noexp_secret");
    let tmp = directory.path().join(".noexp_secret.tmp");
    let keys = ["a".repeat(32_768), "b".repeat(32_768)];
    let mut writer = ChildStore::start(&db);
    writer.call(Operation::SetKey("initial".into()));
    writer.begin_rewrites(keys.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut generations = std::collections::BTreeSet::new();
    let mut reads = 0;
    while generations.len() < 4 || reads < 32 {
        assert!(
            std::time::Instant::now() < deadline,
            "real writer must advance"
        );
        // Read without the sidecar lock: atomic rename must expose a whole document even here.
        let bytes = fs::read(&file).unwrap();
        let document: Value = serde_json::from_slice(&bytes).expect("complete committed JSON");
        let slot = &document["gateways"][GATEWAY_ORIGIN];
        let generation = slot["generation"].as_u64().unwrap();
        let key = slot["api_key"].as_str().unwrap();
        assert!(key == "initial" || keys.iter().any(|expected| expected == key));
        generations.insert(generation);
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        reads += 1;
        std::thread::yield_now();
    }
    writer.crash();
    let committed: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let slot = &committed["gateways"][GATEWAY_ORIGIN];
    let final_key = slot["api_key"].as_str().unwrap();
    assert!(keys.iter().any(|key| key == final_key));
    assert!(slot["generation"].as_u64().unwrap() >= *generations.last().unwrap());
    let mut restarted = ChildStore::start(&db);
    let recovered = restarted.call(Operation::Read);
    assert_eq!(recovered["apiKey"].as_str().unwrap(), final_key);
    assert_eq!(recovered["generation"], slot["generation"]);
    assert!(
        !tmp.exists(),
        "restart removes any unfinished temporary write"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap(),
        committed
    );
    #[cfg(unix)]
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}
