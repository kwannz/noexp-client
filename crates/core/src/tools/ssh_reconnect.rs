//! R12 OpenSSH Connection State Machine, Exponential Backoff & Active Port-Forward Registry
//! (`crates/core/src/tools/ssh_reconnect.rs`, Layer 1).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 1`). Tracks per-host connection states
//! (`Disconnected | Connecting | Connected | Reconnecting { attempt, since } | Failed`),
//! computes bounded exponential backoff (`1s, 2s, 4s, ..., max 30s` up to 5 minutes total),
//! and stores active local port forwards so they can be restored automatically after a
//! dead ControlMaster reconnects.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::watch;

use kernel::{SshHostState, SshPortForward};

/// Explicit error text returned to any SSH tool call while a host is reconnecting (M18 R12).
pub const SSH_RECONNECTING_ERROR_MESSAGE: &str = "连接中断，正在重连";
/// Base backoff interval for the first reconnect attempt (`1s`).
pub const SSH_RECONNECT_BASE_BACKOFF: Duration = Duration::from_secs(1);
/// Maximum exponential backoff cap (`30s`).
pub const SSH_RECONNECT_MAX_BACKOFF: Duration = Duration::from_secs(30);
/// Maximum consecutive failure window (`5 minutes`) before transitioning to `Failed`.
pub const SSH_RECONNECT_MAX_DURATION: Duration = Duration::from_secs(300);

/// Explicit SSH connection lifecycle state (M18 R12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting { attempt: u32, since: String },
    Failed { reason: String },
}

impl SshConnectionState {
    pub fn to_host_state(&self) -> SshHostState {
        match self {
            Self::Disconnected => SshHostState::Disconnected,
            Self::Connecting => SshHostState::Connecting,
            Self::Connected => SshHostState::Connected,
            Self::Reconnecting { .. } => SshHostState::Reconnecting,
            Self::Failed { .. } => SshHostState::Failed,
        }
    }

    pub fn reconnect_meta(&self) -> (Option<u32>, Option<String>) {
        match self {
            Self::Reconnecting { attempt, since } => (Some(*attempt), Some(since.clone())),
            Self::Disconnected | Self::Connecting | Self::Connected | Self::Failed { .. } => {
                (None, None)
            }
        }
    }

    pub fn is_reconnecting(&self) -> bool {
        matches!(self, Self::Reconnecting { .. })
    }
}

/// Computes bounded exponential backoff (`base * 2^(attempt-1)`, capped at `max_cap`).
/// With default `base = 1s` and `max_cap = 30s`: `1s, 2s, 4s, 8s, 16s, 30s, 30s, ...`.
pub fn compute_reconnect_backoff(attempt: u32, base: Duration, max_cap: Duration) -> Duration {
    let shift = attempt.saturating_sub(1).min(10);
    let factor = match 1u32.checked_shl(shift) {
        Some(v) => v,
        None => 1024,
    };
    let scaled = base.saturating_mul(factor);
    if scaled > max_cap {
        max_cap
    } else {
        scaled
    }
}

/// Snapshot of a host's live connection state and tracked port forwards.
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
}

impl Default for HostRuntimeEntry {
    fn default() -> Self {
        Self {
            state: SshConnectionState::Disconnected,
            forwards: Vec::new(),
            last_error: None,
            cancel_reconnect: None,
        }
    }
}

/// Thread-safe registry of per-host connection states, active port forwards, and reconnect handles.
#[derive(Default)]
pub struct SshRuntimeRegistry {
    hosts: Mutex<HashMap<String, HostRuntimeEntry>>,
}

impl SshRuntimeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self, profile_id: &str) -> SshHostRuntimeSnapshot {
        let guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get(profile_id) {
            Some(entry) => SshHostRuntimeSnapshot {
                state: entry.state.clone(),
                forwards: entry.forwards.clone(),
                last_error: entry.last_error.clone(),
            },
            None => SshHostRuntimeSnapshot {
                state: SshConnectionState::Disconnected,
                forwards: Vec::new(),
                last_error: None,
            },
        }
    }

    pub fn mark_connecting(&self, profile_id: &str) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        if let Some(tx) = entry.cancel_reconnect.take() {
            let _sent = tx.send(true);
        }
        entry.state = SshConnectionState::Connecting;
        entry.last_error = None;
    }

    pub fn mark_connected(&self, profile_id: &str) -> Vec<SshPortForward> {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        if let Some(tx) = entry.cancel_reconnect.take() {
            let _sent = tx.send(true);
        }
        entry.state = SshConnectionState::Connected;
        entry.last_error = None;
        entry.forwards.clone()
    }

    pub fn mark_disconnected(&self, profile_id: &str, clear_forwards: bool) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        if let Some(tx) = entry.cancel_reconnect.take() {
            let _sent = tx.send(true);
        }
        entry.state = SshConnectionState::Disconnected;
        entry.last_error = None;
        if clear_forwards {
            entry.forwards.clear();
        }
    }

    /// Transitions a host into `Reconnecting { attempt: 1, since }` if it is not already
    /// reconnecting, returning `Some(cancel_rx)` to drive the background reconnect task.
    /// Returns `None` if a reconnect loop is already active for this host.
    pub fn begin_reconnecting(
        &self,
        profile_id: &str,
        since: String,
    ) -> Option<watch::Receiver<bool>> {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        if entry.state.is_reconnecting() && entry.cancel_reconnect.is_some() {
            return None;
        }
        let (tx, rx) = watch::channel(false);
        entry.state = SshConnectionState::Reconnecting { attempt: 1, since };
        entry.last_error = Some(SSH_RECONNECTING_ERROR_MESSAGE.to_string());
        entry.cancel_reconnect = Some(tx);
        Some(rx)
    }

    pub fn update_reconnect_attempt(&self, profile_id: &str, attempt: u32, err_msg: String) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(entry) = guard.get_mut(profile_id) {
            if let SshConnectionState::Reconnecting { ref since, .. } = entry.state {
                let since_copy = since.clone();
                entry.state = SshConnectionState::Reconnecting {
                    attempt,
                    since: since_copy,
                };
                entry.last_error = Some(err_msg);
            }
        }
    }

    pub fn mark_failed(&self, profile_id: &str, reason: String) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        entry.cancel_reconnect = None;
        entry.state = SshConnectionState::Failed {
            reason: reason.clone(),
        };
        entry.last_error = Some(reason);
    }

    pub fn add_forward(&self, profile_id: &str, forward: SshPortForward) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        entry.forwards.retain(|f| {
            !(f.local_port == forward.local_port && f.remote_port == forward.remote_port)
        });
        entry.forwards.push(forward);
    }

    pub fn remove_forward(&self, profile_id: &str, local_port: u16, remote_port: u16) -> bool {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.get_mut(profile_id) {
            Some(entry) => {
                let before = entry.forwards.len();
                entry
                    .forwards
                    .retain(|f| !(f.local_port == local_port && f.remote_port == remote_port));
                entry.forwards.len() < before
            }
            None => false,
        }
    }

    pub fn replace_forwards(&self, profile_id: &str, forwards: Vec<SshPortForward>) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let entry = guard.entry(profile_id.to_string()).or_default();
        entry.forwards = forwards;
    }

    pub fn remove_host(&self, profile_id: &str) {
        let mut guard = match self.hosts.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(mut entry) = guard.remove(profile_id) {
            if let Some(tx) = entry.cancel_reconnect.take() {
                let _sent = tx.send(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_backoff_schedule_doubles_and_caps_at_30s() {
        let seq: Vec<u64> = (1..=8)
            .map(|attempt| {
                compute_reconnect_backoff(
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
        assert_eq!(reg.snapshot("h1").state.to_host_state(), SshHostState::Failed);
        assert!(reg.remove_forward("h1", 8080, 3000));
        assert!(reg.snapshot("h1").forwards.is_empty());
    }
}
