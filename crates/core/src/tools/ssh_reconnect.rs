//! 职责：OpenSSH 连接状态机（`Disconnected`/`Connecting`/`Connected`/`Reconnecting`/`Failed`/`Stopped`）、指数退避常量与端口转发运行态注册表。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅依赖 `kernel`、`tokio::sync::watch` 与标准库并发原语。
//! 核心不变量：每主机生命周期操作串行；断开取消重连，删除保留排队者共用的门禁。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::sync::watch;

use super::ssh_commands::CommandGroup;
use kernel::{SshHostState, SshPortForward};

pub const SSH_RECONNECTING_ERROR_MESSAGE: &str = "连接中断，正在重连";
pub const SSH_RECONNECT_BASE_BACKOFF: Duration = Duration::from_secs(1);
pub const SSH_RECONNECT_MAX_BACKOFF: Duration = Duration::from_secs(30);
pub const SSH_RECONNECT_MAX_DURATION: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting { attempt: u32, since: String },
    Failed { reason: String },
    Stopped,
}

impl SshConnectionState {
    pub fn to_host_state(&self) -> SshHostState {
        match self {
            Self::Disconnected => SshHostState::Disconnected,
            Self::Connecting => SshHostState::Connecting,
            Self::Connected => SshHostState::Connected,
            Self::Reconnecting { .. } => SshHostState::Reconnecting,
            Self::Failed { .. } => SshHostState::Failed,
            Self::Stopped => SshHostState::Stopped,
        }
    }
    pub fn reconnect_meta(&self) -> (Option<u32>, Option<String>) {
        match self {
            Self::Reconnecting { attempt, since } => (Some(*attempt), Some(since.clone())),
            _ => (None, None),
        }
    }
    pub fn is_reconnecting(&self) -> bool {
        matches!(self, Self::Reconnecting { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHostRuntimeSnapshot {
    pub state: SshConnectionState,
    pub forwards: Vec<SshPortForward>,
    pub last_error: Option<String>,
}

struct HostRuntimeEntry {
    state: SshConnectionState,
    forwards: Vec<SshPortForward>,
    last_error: Option<String>,
    cancel_reconnect: Option<watch::Sender<bool>>,
    commands: Arc<CommandGroup>,
}

impl Default for HostRuntimeEntry {
    fn default() -> Self {
        Self {
            state: SshConnectionState::Disconnected,
            forwards: Vec::new(),
            last_error: None,
            cancel_reconnect: None,
            commands: Arc::default(),
        }
    }
}

impl HostRuntimeEntry {
    fn cancel(&mut self) {
        if let Some(tx) = self.cancel_reconnect.take() {
            let _sent = tx.send(true);
        }
    }
}

#[derive(Default)]
pub struct SshRuntimeRegistry {
    hosts: Mutex<HashMap<String, HostRuntimeEntry>>,
    lifecycle: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
}

impl SshRuntimeRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    fn lock(&self) -> MutexGuard<'_, HashMap<String, HostRuntimeEntry>> {
        self.hosts.lock().unwrap_or_else(|p| p.into_inner())
    }
    pub(super) async fn lock_profile(&self, profile_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let gate = {
            let mut gates = self.lifecycle.lock().unwrap_or_else(|p| p.into_inner());
            gates.retain(|_, gate| gate.strong_count() > 0);
            match gates.get(profile_id).and_then(Weak::upgrade) {
                Some(gate) => gate,
                None => {
                    let gate = Arc::new(tokio::sync::Mutex::new(()));
                    gates.insert(profile_id.into(), Arc::downgrade(&gate));
                    gate
                }
            }
        };
        gate.lock_owned().await
    }
    pub(super) fn commands(&self, profile_id: &str) -> Arc<CommandGroup> {
        Arc::clone(&self.lock().entry(profile_id.into()).or_default().commands)
    }
    pub(super) fn profile_ids(&self) -> Vec<String> {
        // Capture live admission gates before host records: a first command may have
        // passed require_open but not yet inserted its command group.
        let gates = self.lifecycle.lock().unwrap_or_else(|p| p.into_inner());
        let mut ids: std::collections::HashSet<_> = gates
            .iter()
            .filter(|(_, gate)| gate.strong_count() > 0)
            .map(|(id, _)| id.clone())
            .collect();
        ids.extend(self.lock().keys().cloned());
        ids.into_iter().collect()
    }
    pub fn snapshot(&self, profile_id: &str) -> SshHostRuntimeSnapshot {
        match self.lock().get(profile_id) {
            Some(e) => SshHostRuntimeSnapshot {
                state: e.state.clone(),
                forwards: e.forwards.clone(),
                last_error: e.last_error.clone(),
            },
            None => SshHostRuntimeSnapshot {
                state: SshConnectionState::Disconnected,
                forwards: Vec::new(),
                last_error: None,
            },
        }
    }
    pub fn mark_connecting(&self, profile_id: &str) {
        let mut g = self.lock();
        let e = g.entry(profile_id.into()).or_default();
        e.cancel();
        e.commands.reopen();
        (e.state, e.last_error) = (SshConnectionState::Connecting, None);
    }
    pub fn mark_connected(&self, profile_id: &str) -> Vec<SshPortForward> {
        let mut g = self.lock();
        let e = g.entry(profile_id.into()).or_default();
        e.cancel();
        (e.state, e.last_error) = (SshConnectionState::Connected, None);
        e.forwards.clone()
    }
    pub fn mark_stopped(&self, profile_id: &str) {
        let mut g = self.lock();
        let e = g.entry(profile_id.into()).or_default();
        e.cancel();
        (e.state, e.last_error) = (SshConnectionState::Stopped, None);
        e.forwards.clear();
    }
    pub fn begin_reconnecting(
        &self,
        profile_id: &str,
        since: String,
    ) -> Option<watch::Receiver<bool>> {
        let mut g = self.lock();
        let e = g.entry(profile_id.into()).or_default();
        if e.state.is_reconnecting() && e.cancel_reconnect.is_some() {
            return None;
        }
        let (tx, rx) = watch::channel(false);
        e.state = SshConnectionState::Reconnecting { attempt: 1, since };
        e.last_error = Some(SSH_RECONNECTING_ERROR_MESSAGE.into());
        e.cancel_reconnect = Some(tx);
        Some(rx)
    }
    pub fn update_reconnect_attempt(&self, profile_id: &str, attempt: u32, err_msg: String) {
        if let Some(e) = self.lock().get_mut(profile_id) {
            if let SshConnectionState::Reconnecting { since, .. } = &e.state {
                e.state = SshConnectionState::Reconnecting {
                    attempt,
                    since: since.clone(),
                };
                e.last_error = Some(err_msg);
            }
        }
    }
    pub fn mark_failed(&self, profile_id: &str, reason: String) {
        let mut g = self.lock();
        let e = g.entry(profile_id.into()).or_default();
        e.cancel_reconnect = None;
        e.state = SshConnectionState::Failed {
            reason: reason.clone(),
        };
        e.last_error = Some(reason);
    }
    pub fn add_forward(&self, profile_id: &str, forward: SshPortForward) {
        let mut g = self.lock();
        let e = g.entry(profile_id.into()).or_default();
        e.forwards
            .retain(|f| (f.local_port, f.remote_port) != (forward.local_port, forward.remote_port));
        e.forwards.push(forward);
    }
    pub fn remove_forward(&self, profile_id: &str, local_port: u16, remote_port: u16) -> bool {
        let mut g = self.lock();
        let Some(e) = g.get_mut(profile_id) else {
            return false;
        };
        let before = e.forwards.len();
        e.forwards
            .retain(|f| (f.local_port, f.remote_port) != (local_port, remote_port));
        e.forwards.len() < before
    }
    pub fn replace_forwards(&self, profile_id: &str, forwards: Vec<SshPortForward>) {
        self.lock().entry(profile_id.into()).or_default().forwards = forwards;
    }
    pub fn remove_host(&self, profile_id: &str) {
        if let Some(mut e) = self.lock().remove(profile_id) {
            e.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::backoff::exponential_backoff;

    #[tokio::test]
    async fn deleted_hosts_release_runtime_records_and_unused_profile_gates() {
        let registry = SshRuntimeRegistry::new();
        for number in 0..32 {
            let id = format!("deleted-{number}");
            let gate = registry.lock_profile(&id).await;
            assert!(
                registry.lock().is_empty(),
                "a missing profile allocated runtime data"
            );
            registry.mark_connected(&id);
            registry.remove_host(&id);
            assert!(registry.lock().is_empty(), "deletion retained runtime data");
            drop(gate);
        }
        let gates = registry.lifecycle.lock().unwrap();
        assert_eq!(gates.len(), 1, "expired profile gates accumulated");
        assert!(gates.values().all(|gate| gate.upgrade().is_none()));
    }

    #[test]
    fn reconnect_backoff_schedule_doubles_and_caps_at_30s() {
        let seq: Vec<u64> = (1..=8)
            .map(|attempt| {
                exponential_backoff(
                    attempt,
                    SSH_RECONNECT_BASE_BACKOFF,
                    SSH_RECONNECT_MAX_BACKOFF,
                )
                .as_secs()
            })
            .collect();
        assert_eq!(seq, vec![1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn runtime_registry_tracks_state_transitions_and_forwards() {
        let reg = SshRuntimeRegistry::new();
        assert_eq!(reg.snapshot("h1").state, SshConnectionState::Disconnected);

        reg.mark_connecting("h1");
        assert_eq!(reg.snapshot("h1").state, SshConnectionState::Connecting);

        reg.mark_connected("h1");
        assert_eq!(reg.snapshot("h1").state, SshConnectionState::Connected);

        reg.add_forward(
            "h1",
            SshPortForward {
                local_port: 8080,
                remote_port: 3000,
                requested_local_port: 8080,
                notice: None,
            },
        );
        assert_eq!(reg.snapshot("h1").forwards.len(), 1);

        let rx = reg.begin_reconnecting("h1", "2026-12-01T00:00:00Z".to_string());
        assert!(rx.is_some());
        assert!(reg.snapshot("h1").state.is_reconnecting());
        // Duplicate begin_reconnecting while active returns None.
        assert!(reg
            .begin_reconnecting("h1", "2026-12-01T00:00:01Z".to_string())
            .is_none());

        reg.update_reconnect_attempt("h1", 2, "connection refused".to_string());
        assert_eq!(reg.snapshot("h1").state.reconnect_meta().0, Some(2));

        reg.mark_failed("h1", "timed out after 5 minutes".to_string());
        assert_eq!(
            reg.snapshot("h1").state.to_host_state(),
            SshHostState::Failed
        );
        assert!(reg.remove_forward("h1", 8080, 3000));
        assert!(reg.snapshot("h1").forwards.is_empty());
    }
}
