//! 职责：驱动真实 `KeyringSecretStore`、钥匙串锁/解锁切换与 `0600` `.noexp_secret` 对账，导出 `OAuthRefreshAndKeychain.tla` 运行时状态轨迹。
//! 边界与依赖：归属 `crates/store/tests/` 独立集成测试，仅访问临时目录与内存可控 `KeyringProvider`，零触碰宿主系统钥匙串。
//! 核心不变量/约束：每步状态直接从落盘 `.noexp_secret` 与 `KeyringProvider` 真实 JSON 解析；已消费旧 refresh token 绝不复活或重放。

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{Secret, GATEWAY_ORIGIN};
use serde::Serialize;
use serde_json::{json, Value};
use store::{GatewaySignIn, KeyringProvider, KeyringSecretStore};

#[derive(Default)]
struct ToggleableKeyring {
    locked: AtomicBool,
    payload: Mutex<Option<String>>,
}

impl ToggleableKeyring {
    fn set_locked(&self, locked: bool) {
        self.locked.store(locked, Ordering::SeqCst);
    }

    fn is_locked(&self) -> bool {
        self.locked.load(Ordering::SeqCst)
    }

    fn raw_payload(&self) -> Option<String> {
        self.payload.lock().expect("lock").clone()
    }
}

impl KeyringProvider for ToggleableKeyring {
    fn get_password(&self, _service: &str, _account: &str) -> Result<Option<String>, String> {
        if self.is_locked() {
            return Err("OS keychain is locked".into());
        }
        Ok(self.raw_payload())
    }

    fn set_password(&self, _service: &str, _account: &str, secret: &str) -> Result<(), String> {
        if self.is_locked() {
            return Err("OS keychain is locked".into());
        }
        *self.payload.lock().expect("lock") = Some(secret.to_owned());
        Ok(())
    }

    fn delete_password(&self, _service: &str, _account: &str) -> Result<(), String> {
        if self.is_locked() {
            return Err("OS keychain is locked".into());
        }
        *self.payload.lock().expect("lock") = None;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
struct TraceSlot {
    tok: u64,
    gen: u64,
    ts: i64,
}

#[derive(Debug, Clone, Copy, Serialize)]
struct TraceFbSlot {
    tok: u64,
    gen: u64,
    ts: i64,
    blind: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OAuthTraceState {
    server_grant_gen: u64,
    consumed_tokens: Vec<u64>,
    keychain_locked: bool,
    kc_slot: TraceSlot,
    fb_present: bool,
    fb_slot: TraceFbSlot,
    mem_loaded: bool,
    mem_observed_kc: bool,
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

fn parse_token_id(raw: Option<&str>) -> u64 {
    raw.and_then(|s| s.strip_prefix("rt-"))
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or(0)
}

fn parse_doc_slot(raw_json: Option<&str>) -> (TraceSlot, bool) {
    let Some(raw) = raw_json else {
        return (
            TraceSlot {
                tok: 0,
                gen: 0,
                ts: 0,
            },
            false,
        );
    };
    let val: Value = serde_json::from_str(raw).expect("valid gateway doc json");
    let Some(slot) = val.get("gateways").and_then(|g| g.get(GATEWAY_ORIGIN)) else {
        return (
            TraceSlot {
                tok: 0,
                gen: 0,
                ts: 0,
            },
            false,
        );
    };
    let tok = parse_token_id(
        slot.get("oauth")
            .and_then(|o| o.get("refresh_token"))
            .and_then(Value::as_str),
    );
    let gen = slot.get("generation").and_then(Value::as_u64).unwrap_or(0);
    let ts = slot
        .get("updated_at_ms")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let blind = slot
        .get("blind_degraded")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    (TraceSlot { tok, gen, ts }, blind)
}

fn sign_in_for(tok: u64) -> GatewaySignIn {
    GatewaySignIn {
        client_id: "noexp-formal-client".into(),
        refresh_token: Secret::new(format!("rt-{tok}")),
    }
}

fn new_store(fb_path: &Path, provider: &Arc<ToggleableKeyring>) -> KeyringSecretStore {
    KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "gateway_api_key",
        fb_path.to_path_buf(),
        Arc::clone(provider) as Arc<dyn KeyringProvider>,
    )
}

struct OAuthHarness {
    fb_path: PathBuf,
    provider: Arc<ToggleableKeyring>,
    store: KeyringSecretStore,
    server_grant_gen: u64,
    consumed: Vec<u64>,
    mem_loaded: bool,
    mem_observed_kc: bool,
    mem_slot: TraceSlot,
    rot_phase: &'static str,
    inflight_old_tok: u64,
    inflight_new_tok: u64,
    clock: i64,
    stale_replay_detected: bool,
    steps: Vec<TraceStep>,
}

impl OAuthHarness {
    fn bootstrap(dir: &Path) -> Self {
        let fb_path = dir.join(".noexp_secret");
        let provider = Arc::new(ToggleableKeyring::default());
        let store = new_store(&fb_path, &provider);
        store.set_sign_in(&sign_in_for(1)).expect("seed tok 1");
        let (kc, _) = parse_doc_slot(provider.raw_payload().as_deref());
        assert_eq!((kc.tok, kc.gen), (1, 1));
        assert!(!fb_path.exists());
        let mut h = Self {
            fb_path,
            provider,
            store,
            server_grant_gen: 1,
            consumed: Vec::new(),
            mem_loaded: true,
            mem_observed_kc: true,
            mem_slot: kc,
            rot_phase: "idle",
            inflight_old_tok: 0,
            inflight_new_tok: 0,
            clock: kc.ts.max(1),
            stale_replay_detected: false,
            steps: Vec::new(),
        };
        h.record("Init");
        h
    }

    fn snapshot(&mut self) -> OAuthTraceState {
        let (kc_slot, _) = parse_doc_slot(self.provider.raw_payload().as_deref());
        let fb_raw = std::fs::read_to_string(&self.fb_path).ok();
        let fb_present = fb_raw.as_deref().is_some_and(|s| !s.trim().is_empty());
        if fb_present {
            #[cfg(unix)]
            {
                let mode = std::fs::metadata(&self.fb_path)
                    .expect("fb metadata")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "fallback secret file must be 0600");
            }
        }
        let (fb_base, fb_blind) = parse_doc_slot(fb_raw.as_deref());
        self.clock = self.clock.max(kc_slot.ts).max(fb_base.ts);
        let mut consumed_sorted = self.consumed.clone();
        consumed_sorted.sort_unstable();
        consumed_sorted.dedup();
        OAuthTraceState {
            server_grant_gen: self.server_grant_gen,
            consumed_tokens: consumed_sorted,
            keychain_locked: self.provider.is_locked(),
            kc_slot,
            fb_present,
            fb_slot: TraceFbSlot {
                tok: fb_base.tok,
                gen: fb_base.gen,
                ts: fb_base.ts,
                blind: fb_blind,
            },
            mem_loaded: self.mem_loaded,
            mem_observed_kc: self.mem_observed_kc,
            mem_slot: self.mem_slot,
            rot_phase: self.rot_phase,
            inflight_old_tok: self.inflight_old_tok,
            inflight_new_tok: self.inflight_new_tok,
            clock: self.clock,
            stale_replay_detected: self.stale_replay_detected,
        }
    }

    fn record(&mut self, action: &'static str) {
        let state = self.snapshot();
        self.steps.push(TraceStep { action, state });
    }

    fn sync_mem_from_store(&mut self) {
        let rec = self
            .store
            .slot_record(GATEWAY_ORIGIN)
            .expect("read slot_record");
        self.mem_slot = match rec {
            Some(r) => TraceSlot {
                tok: r
                    .value
                    .and_then(|v| v.oauth)
                    .map(|o| parse_token_id(Some(o.refresh_token.expose())))
                    .unwrap_or(0),
                gen: r.generation,
                ts: r.updated_at_ms,
            },
            None => TraceSlot {
                tok: 0,
                gen: 0,
                ts: 0,
            },
        };
        self.mem_loaded = true;
        if !self.provider.is_locked() {
            self.mem_observed_kc = true;
        }
    }

    fn toggle_lock(&mut self) {
        self.provider.set_locked(!self.provider.is_locked());
        self.record("ToggleKeychainLock");
    }

    fn begin_refresh_read(&mut self) {
        let current = self
            .store
            .get_sign_in()
            .expect("get_sign_in")
            .expect("active sign-in present");
        let tok = parse_token_id(Some(current.refresh_token.expose()));
        assert!(tok > 0);
        self.inflight_old_tok = tok;
        self.rot_phase = "read_saved";
        self.record("BeginRefreshRead");
    }

    fn consume_local_before_send(&mut self) {
        self.store
            .clear_account(false)
            .expect("clear_account before send");
        self.sync_mem_from_store();
        assert_eq!(self.mem_slot.tok, 0, "local refresh token must be cleared");
        self.rot_phase = "cleared_before_send";
        self.record("ConsumeLocalBeforeSend");
    }

    fn network_fail_before_send(&mut self) {
        let restore_tok = self.inflight_old_tok;
        self.store
            .set_sign_in(&sign_in_for(restore_tok))
            .expect("restore sign-in when token never left machine");
        self.sync_mem_from_store();
        assert_eq!(self.mem_slot.tok, restore_tok);
        self.inflight_old_tok = 0;
        self.rot_phase = "idle";
        self.record("NetworkFailBeforeSend");
    }

    fn send_refresh_to_gateway(&mut self) {
        let sent = self.inflight_old_tok;
        if self.consumed.contains(&sent) {
            self.stale_replay_detected = true;
            self.server_grant_gen = 0;
            self.inflight_old_tok = 0;
            self.inflight_new_tok = 0;
            self.rot_phase = "idle";
        } else {
            self.consumed.push(sent);
            self.server_grant_gen += 1;
            self.inflight_new_tok = self.server_grant_gen;
            self.rot_phase = "received_new";
        }
        self.record("SendRefreshToGateway");
    }

    fn save_renewed_token(&mut self) {
        let next_tok = self.inflight_new_tok;
        self.store
            .set_sign_in(&sign_in_for(next_tok))
            .expect("save renewed token");
        self.sync_mem_from_store();
        assert_eq!(self.mem_slot.tok, next_tok);
        self.inflight_old_tok = 0;
        self.inflight_new_tok = 0;
        self.rot_phase = "idle";
        self.record("SaveRenewedToken");
    }

    fn crash_and_restart(&mut self) {
        self.store = new_store(&self.fb_path, &self.provider);
        self.mem_loaded = false;
        self.mem_observed_kc = false;
        self.mem_slot = TraceSlot {
            tok: 0,
            gen: 0,
            ts: 0,
        };
        self.rot_phase = "idle";
        self.inflight_old_tok = 0;
        self.inflight_new_tok = 0;
        self.clock += 1;
        self.record("CrashAndRestart");
    }

    fn reload_store(&mut self) {
        let _loaded = self.store.get_sign_in().expect("reload sign-in");
        self.sync_mem_from_store();
        self.record("ReloadStore");
    }
}

fn resolve_trace_dir() -> (Option<tempfile::TempDir>, PathBuf) {
    if let Some(dir) = std::env::var_os("NOEXP_FORMAL_TRACE_DIR") {
        let path = PathBuf::from(dir);
        std::fs::create_dir_all(&path).expect("create NOEXP_FORMAL_TRACE_DIR");
        (None, path)
    } else {
        let tmp = tempfile::tempdir().expect("temp trace dir");
        let path = tmp.path().to_path_buf();
        (Some(tmp), path)
    }
}

fn write_trace_file(out_dir: &Path, file_name: &str, max_rotations: u64, steps: &[TraceStep]) {
    let doc = json!({
        "protocol": "OAuthRefreshAndKeychain",
        "scenario": file_name.trim_end_matches(".json"),
        "constants": { "MaxRotations": max_rotations },
        "steps": steps,
    });
    let path = out_dir.join(file_name);
    let encoded = serde_json::to_string_pretty(&doc).expect("encode trace");
    std::fs::write(&path, encoded).expect("write trace json");
    let parsed: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read back trace"))
            .expect("parse back trace");
    assert!(parsed["steps"].as_array().expect("steps array").len() >= 4);
}

#[test]
fn export_oauth_refresh_and_keychain_runtime_traces() {
    let (_guard, out_dir) = resolve_trace_dir();

    // Trace 1: Pre-send network failure preserves credential + normal rotation consumes old token cleanly.
    {
        let work = tempfile::tempdir().expect("work1");
        let mut h = OAuthHarness::bootstrap(work.path());
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.network_fail_before_send();
        assert_eq!(h.mem_slot.tok, 1);

        h.begin_refresh_read();
        h.consume_local_before_send();
        h.send_refresh_to_gateway();
        h.save_renewed_token();
        assert_eq!(h.mem_slot.tok, 2);
        assert!(!h.stale_replay_detected);
        write_trace_file(
            &out_dir,
            "oauth_rotation_normal_and_presend_fail.json",
            3,
            &h.steps,
        );
    }

    // Trace 2: Keychain locks mid-session -> degrades to 0600 .noexp_secret -> crash/restart -> unlock reconciles without resurrecting tok 1.
    {
        let work = tempfile::tempdir().expect("work2");
        let mut h = OAuthHarness::bootstrap(work.path());
        h.toggle_lock();
        assert!(h.provider.is_locked());

        h.begin_refresh_read();
        h.consume_local_before_send();
        assert!(h.store.is_degraded());
        h.send_refresh_to_gateway();
        h.save_renewed_token();
        assert!(h.fb_path.exists());

        h.crash_and_restart();
        h.toggle_lock();
        assert!(!h.provider.is_locked());
        h.reload_store();
        assert_eq!(
            h.mem_slot.tok, 2,
            "reconciliation must keep higher-gen tok 2"
        );
        assert!(
            !h.fb_path.exists(),
            "fallback file must be retired after keychain sync"
        );
        assert!(!h.stale_replay_detected);
        write_trace_file(
            &out_dir,
            "oauth_keychain_lock_degrade_and_reconcile.json",
            3,
            &h.steps,
        );
    }

    // Trace 3: Keychain locked -> local tombstone written to .noexp_secret -> token consumed -> crash BEFORE saving new token -> unlock + restart never resurrects consumed tok 1.
    {
        let work = tempfile::tempdir().expect("work3");
        let mut h = OAuthHarness::bootstrap(work.path());
        h.toggle_lock();
        h.begin_refresh_read();
        h.consume_local_before_send();
        h.send_refresh_to_gateway();
        // Crash right after gateway consumed tok 1, before tok 2 reaches disk!
        h.crash_and_restart();
        h.toggle_lock();
        h.reload_store();
        assert_eq!(
            h.mem_slot.tok, 0,
            "higher-gen deletion tombstone in .noexp_secret must defeat stale tok 1 in keychain"
        );
        assert!(h
            .store
            .get_sign_in()
            .expect("sign-in after crash")
            .is_none());
        assert!(!h.stale_replay_detected);
        write_trace_file(
            &out_dir,
            "oauth_crash_mid_rotation_never_replays_consumed_token.json",
            3,
            &h.steps,
        );
    }
}
