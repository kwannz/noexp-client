//! 职责：验证主机探测缓存与重连状态机的调用边界。
//! 边界与依赖：测试专用端口只覆盖原有计数场景；真实退出由本机 sshd 套件验证。
//! 核心不变量：未覆盖的能力显式失败，不把端口计数测试当作真实 SSH 生命周期证据。
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use kernel::SshRawOutput;
use store::SqliteStore;

struct CountingSshDriver {
    check_calls: Arc<AtomicUsize>,
}

#[async_trait]
impl SshDriver for CountingSshDriver {
    fn shutdown(&self) -> AppResult<()> {
        unreachable!("shutdown is outside this probe-only test")
    }

    async fn forward_port(
        &self,
        _host: &kernel::SshHostConfig,
        _local_port: u16,
        _remote_port: u16,
    ) -> kernel::AppResult<kernel::SshPortForward> {
        unreachable!("forward_port is outside this test")
    }
    async fn cancel_forward(
        &self,
        _host: &kernel::SshHostConfig,
        _local_port: u16,
        _remote_port: u16,
    ) -> kernel::AppResult<bool> {
        unreachable!("cancel_forward is outside this test")
    }
    async fn host_key_target(
        &self,
        _alias: &str,
    ) -> kernel::AppResult<(String, u16, std::path::PathBuf)> {
        unreachable!("host_key_target is outside this test")
    }
    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        Ok(Vec::new())
    }
    async fn check_state(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
        self.check_calls.fetch_add(1, Ordering::SeqCst);
        Ok(SshHostState::DirectAvailable)
    }
    async fn connect(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
        Ok(SshHostState::Connected)
    }
    async fn disconnect(&self, _host: &SshHostConfig) -> AppResult<()> {
        Ok(())
    }
    async fn run_command(
        &self,
        _host: &SshHostConfig,
        _command: &str,
        _timeout: Duration,
        _cancel: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput> {
        unreachable!()
    }
}

#[tokio::test]
async fn ssh_probe_cache_skips_when_empty_and_reprobes_when_alias_or_connection_changes() {
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let calls = Arc::new(AtomicUsize::new(0));
    let driver: Arc<dyn SshDriver> = Arc::new(CountingSshDriver {
        check_calls: Arc::clone(&calls),
    });
    let mgr = SshManager::new(Arc::clone(&store), driver);
    let probes = || calls.load(Ordering::SeqCst);

    // 0 configured hosts -> completely skips SSH probing.
    assert!(mgr
        .probe_profiles_cached()
        .await
        .expect("empty probe")
        .is_empty());
    assert_eq!(probes(), 0);

    let host = SshHostConfig {
        id: "host-1".to_string(),
        alias: "staging-box".to_string(),
        label: "Staging".to_string(),
        read_only_mode: true,
        updated_at: String::new(),
        remote_dir: None,
    };
    mgr.save_profile(&host).await.expect("save host");
    assert_eq!(probes(), 1, "save_profile probes once for returned summary");

    // The hot path reuses that probe within the 30s TTL.
    assert_eq!(
        mgr.probe_profiles_cached()
            .await
            .expect("cached probe")
            .len(),
        1
    );
    assert_eq!(
        mgr.probe_profiles_cached()
            .await
            .expect("cached probe")
            .len(),
        1
    );
    assert_eq!(probes(), 1, "probes within 30s TTL must not re-probe");

    // Connecting changes the runtime connection state, so the next listing probes again.
    mgr.connect_profile("host-1", true).await.expect("connect");
    let listed = mgr
        .probe_profiles_cached()
        .await
        .expect("probe after connect");
    assert_eq!(probes(), 2);
    mgr.disconnect_profile("host-1").await.expect("disconnect");
    let after = mgr
        .probe_profiles_cached()
        .await
        .expect("probe after disconnect");
    assert_eq!(
        probes(),
        3,
        "an explicit disconnect drops the recorded probe"
    );
    assert_eq!((listed.len(), after.len()), (1, 1));

    // Deleting the host empties the next listing with 0 probes.
    assert!(mgr.delete_profile("host-1").await.expect("delete host"));
    assert!(mgr
        .probe_profiles_cached()
        .await
        .expect("probe after delete")
        .is_empty());
    assert_eq!(probes(), 3);
}

/// GOV-032: profiles come from SQLite on every probe listing; only probe results are cached.
#[tokio::test]
async fn ssh_profile_store_writes_reach_the_next_probe_listing_without_invalidation() {
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let calls = Arc::new(AtomicUsize::new(0));
    let driver: Arc<dyn SshDriver> = Arc::new(CountingSshDriver {
        check_calls: Arc::clone(&calls),
    });
    let mgr = SshManager::new(Arc::clone(&store), driver);
    assert!(mgr
        .probe_profiles_cached()
        .await
        .expect("empty listing")
        .is_empty());

    let mut host = SshHostConfig {
        id: "host-1".into(),
        alias: "staging-box".into(),
        label: "Staging".into(),
        read_only_mode: true,
        updated_at: String::new(),
        remote_dir: None,
    };
    store.save_ssh_profile(&host).expect("store save");
    let listed = mgr
        .probe_profiles_cached()
        .await
        .expect("listing after save");
    assert_eq!(
        listed.len(),
        1,
        "a saved profile must appear in the next probe listing"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    host.label = "Staging (renamed)".into();
    store.save_ssh_profile(&host).expect("store rename");
    let listed = mgr
        .probe_profiles_cached()
        .await
        .expect("listing after rename");
    assert_eq!(listed[0].label, "Staging (renamed)");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a label change reuses the alias's fresh probe"
    );

    host.alias = "prod-box".into();
    store.save_ssh_profile(&host).expect("store alias change");
    let listed = mgr
        .probe_profiles_cached()
        .await
        .expect("listing after alias change");
    assert_eq!(listed[0].alias, "prod-box");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "a new alias is probed again"
    );

    assert!(store.delete_ssh_profile("host-1").expect("store delete"));
    assert!(mgr
        .probe_profiles_cached()
        .await
        .expect("listing after delete")
        .is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

struct FlakyReconnectDriver {
    master_alive: Arc<std::sync::atomic::AtomicBool>,
    drop_on_exec: Arc<std::sync::atomic::AtomicBool>,
    connect_failures_remaining: Arc<AtomicUsize>,
    restored_forwards: Arc<Mutex<Vec<(u16, u16)>>>,
}

#[async_trait]
impl SshDriver for FlakyReconnectDriver {
    fn shutdown(&self) -> AppResult<()> {
        unreachable!("shutdown is outside this reconnect-only test")
    }

    fn list_config_aliases(&self) -> kernel::AppResult<Vec<kernel::SshConfigAlias>> {
        unreachable!("list_config_aliases is outside this test")
    }
    async fn host_key_target(
        &self,
        _alias: &str,
    ) -> kernel::AppResult<(String, u16, std::path::PathBuf)> {
        unreachable!("host_key_target is outside this test")
    }
    async fn check_state(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
        if self.master_alive.load(Ordering::SeqCst) {
            Ok(SshHostState::Connected)
        } else {
            Ok(SshHostState::Disconnected)
        }
    }
    async fn connect(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
        let prev = self.connect_failures_remaining.load(Ordering::SeqCst);
        if prev > 0 {
            self.connect_failures_remaining
                .fetch_sub(1, Ordering::SeqCst);
            return Err(AppError::Ssh(
                "simulated transient network drop".to_string(),
            ));
        }
        self.master_alive.store(true, Ordering::SeqCst);
        Ok(SshHostState::Connected)
    }
    async fn disconnect(&self, _host: &SshHostConfig) -> AppResult<()> {
        self.master_alive.store(false, Ordering::SeqCst);
        Ok(())
    }
    async fn run_command(
        &self,
        _host: &SshHostConfig,
        command: &str,
        _timeout: Duration,
        _cancel: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput> {
        if self.drop_on_exec.swap(false, Ordering::SeqCst) {
            self.master_alive.store(false, Ordering::SeqCst);
            return Err(AppError::Ssh("mux client broken pipe".to_string()));
        }
        Ok(SshRawOutput {
            exit_code: 0,
            stdout: format!("ok:{command}"),
            stderr: String::new(),
            duration_ms: 5,
        })
    }
    async fn forward_port(
        &self,
        _host: &SshHostConfig,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshPortForward> {
        self.restored_forwards
            .lock()
            .expect("lock forwards")
            .push((local_port, remote_port));
        Ok(SshPortForward {
            local_port,
            remote_port,
            requested_local_port: local_port,
            notice: None,
        })
    }
    async fn cancel_forward(
        &self,
        _host: &SshHostConfig,
        _local_port: u16,
        _remote_port: u16,
    ) -> AppResult<bool> {
        Ok(true)
    }
}

#[tokio::test]
async fn r12_dead_master_returns_reconnecting_error_and_restores_forwards_after_backoff() {
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
    let master_alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let drop_on_exec = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let connect_failures = Arc::new(AtomicUsize::new(0));
    let forwards_log = Arc::new(Mutex::new(Vec::<(u16, u16)>::new()));
    let driver: Arc<dyn SshDriver> = Arc::new(FlakyReconnectDriver {
        master_alive: Arc::clone(&master_alive),
        drop_on_exec: Arc::clone(&drop_on_exec),
        connect_failures_remaining: Arc::clone(&connect_failures),
        restored_forwards: Arc::clone(&forwards_log),
    });
    let emitted_states = Arc::new(Mutex::new(Vec::<SshHostState>::new()));
    let emitted_c = Arc::clone(&emitted_states);
    let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
        if let RunEvent::SshStatusUpdated(summary) = ev {
            emitted_c.lock().expect("lock").push(summary.state);
        }
    });
    let mgr = SshManager::new(Arc::clone(&store), driver)
        .with_status_sink(sink)
        .with_reconnect_timing(
            Duration::from_millis(25),
            Duration::from_millis(80),
            Duration::from_secs(5),
        );

    let host = SshHostConfig {
        id: "r12-host".to_string(),
        alias: "lab-r12".to_string(),
        label: "Lab R12".to_string(),
        read_only_mode: true,
        updated_at: String::new(),
        remote_dir: None,
    };
    mgr.save_profile(&host).await.expect("save");
    let connected = mgr
        .connect_profile("r12-host", true)
        .await
        .expect("connect");
    assert_eq!(connected.state, SshHostState::Connected);

    let with_fwd = mgr
        .add_port_forward("r12-host", 18080, 3000)
        .await
        .expect("add forward");
    assert_eq!(with_fwd.forwards.len(), 1);
    assert_eq!(with_fwd.forwards[0].local_port, 18080);

    // Simulate ControlMaster death and 1 transient reconnect failure before recovery.
    master_alive.store(false, Ordering::SeqCst);
    connect_failures.store(1, Ordering::SeqCst);

    // Tool execution MUST return explicit "连接中断，正在重连" (NEVER fake success)!
    let err = mgr
        .execute_command_for_conversation(None, "r12-host", "uptime", 4096, None)
        .await
        .expect_err("must fail while reconnecting");
    assert_eq!(err.code(), "SSH-024");
    assert!(
        err.to_string().contains("连接中断，正在重连"),
        "expected explicit reconnecting message, got: {err}"
    );

    // Second call while still reconnecting also fails explicitly with "连接中断，正在重连".
    let err2 = mgr
        .add_port_forward("r12-host", 18081, 3001)
        .await
        .expect_err("forward while reconnecting must fail");
    assert!(err2.to_string().contains("连接中断，正在重连"));

    // Wait for backoff reconnect + automatic forward restoration.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let summary = mgr.get_profile("r12-host").await.expect("get profile");
        if summary.state == SshHostState::Connected {
            assert_eq!(summary.forwards.len(), 1);
            assert_eq!(summary.forwards[0].local_port, 18080);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "host did not reconnect in time; state={:?}",
            summary.state
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Forward (18080 -> 3000) was added once initially and restored once on reconnect = 2 calls!
    let logged = forwards_log.lock().expect("lock").clone();
    assert_eq!(logged, vec![(18080, 3000), (18080, 3000)]);

    // Mid-command ControlMaster drop: check_state passes before exec, master dies during run_command.
    // SshManager MUST immediately enter Reconnecting and restore forwards after backoff!
    drop_on_exec.store(true, Ordering::SeqCst);
    connect_failures.store(1, Ordering::SeqCst);
    let mid_err = mgr
        .execute_command_for_conversation(None, "r12-host", "df -h", 4096, None)
        .await
        .expect_err("mid-command drop must fail");
    assert!(mid_err.to_string().contains("连接中断，正在重连"));
    let mid_snap = mgr.runtime.snapshot("r12-host");
    assert!(
        matches!(mid_snap.state, SshConnectionState::Reconnecting { .. }),
        "mid-command drop must immediately transition host into Reconnecting, got: {:?}",
        mid_snap.state
    );
    let mid_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let summary = mgr.get_profile("r12-host").await.expect("poll mid");
        if summary.state == SshHostState::Connected {
            break;
        }
        assert!(
            Instant::now() < mid_deadline,
            "mid-command reconnect timed out"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(forwards_log.lock().expect("lock").len(), 3);

    let states = emitted_states.lock().expect("lock").clone();
    assert!(states.contains(&SshHostState::Reconnecting));
    assert!(states.contains(&SshHostState::Connected));

    // Now test 5-minute failure timeout (scaled to 60ms for unit test) -> Failed state!
    let mgr_fail = SshManager::new(
        Arc::clone(&store),
        Arc::new(FlakyReconnectDriver {
            master_alive: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            drop_on_exec: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            connect_failures_remaining: Arc::new(AtomicUsize::new(999)),
            restored_forwards: Arc::new(Mutex::new(Vec::new())),
        }),
    )
    .with_reconnect_timing(
        Duration::from_millis(15),
        Duration::from_millis(30),
        Duration::from_millis(45),
    );
    // Simulate previously connected state, then dead master detected on probe.
    mgr_fail.runtime.mark_connected("r12-host");
    let _ = mgr_fail
        .get_profile("r12-host")
        .await
        .expect("trigger reconnect");
    let fail_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let summary = mgr_fail.get_profile("r12-host").await.expect("poll");
        if summary.state == SshHostState::Failed {
            assert!(summary
                .last_error
                .as_deref()
                .unwrap_or("")
                .contains("Connect"));
            break;
        }
        assert!(
            Instant::now() < fail_deadline,
            "expected Failed after consecutive reconnect failures, got {:?}",
            summary.state
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
