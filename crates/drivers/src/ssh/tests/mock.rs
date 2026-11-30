use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::watch;

use kernel::{AppError, AppResult, SshConfigAlias, SshDriver, SshHostConfig, SshHostState, SshRawOutput};

/// Deterministic in-memory `SshDriver` for unit and integration tests.
#[derive(Clone, Default)]
pub struct MockSshExecutor {
    state: Arc<Mutex<MockSshState>>,
}

#[derive(Default)]
struct MockSshState {
    next_output: Option<SshRawOutput>,
    recorded_commands: Vec<(String, String)>,
    connected_aliases: HashSet<String>,
    config_aliases: Vec<SshConfigAlias>,
}

impl MockSshExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_next_output(&self, output: SshRawOutput) {
        if let Ok(mut guard) = self.state.lock() {
            guard.next_output = Some(output);
        }
    }

    pub fn set_config_aliases(&self, aliases: Vec<SshConfigAlias>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.config_aliases = aliases;
        }
    }

    pub fn recorded_commands(&self) -> Vec<(String, String)> {
        self.state
            .lock()
            .map(|g| g.recorded_commands.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl SshDriver for MockSshExecutor {
    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        let guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        Ok(guard.config_aliases.clone())
    }

    async fn check_state(&self, host: &SshHostConfig) -> AppResult<SshHostState> {
        let guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        Ok(if guard.connected_aliases.contains(&host.alias) {
            SshHostState::Connected
        } else {
            SshHostState::Disconnected
        })
    }

    async fn connect(&self, host: &SshHostConfig) -> AppResult<SshHostState> {
        let mut guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        guard.connected_aliases.insert(host.alias.clone());
        Ok(SshHostState::Connected)
    }

    async fn disconnect(&self, host: &SshHostConfig) -> AppResult<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        guard.connected_aliases.remove(&host.alias);
        Ok(())
    }

    async fn run_command(
        &self,
        host: &SshHostConfig,
        command: &str,
        _timeout: Duration,
        _cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput> {
        let mut guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        guard
            .recorded_commands
            .push((host.alias.clone(), command.to_string()));
        if let Some(output) = guard.next_output.take() {
            return Ok(output);
        }
        Ok(SshRawOutput {
            exit_code: 0,
            stdout: format!("mock-ssh({})> {command}\nok\n", host.alias),
            stderr: String::new(),
            duration_ms: 12,
        })
    }
}
