use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::error::{AppError, AppResult};
use crate::models::SshProfile;
use crate::ssh::client::{SshExecutor, SshRawOutput};

/// Deterministic in-memory `SshExecutor` for unit and integration tests.
#[derive(Clone, Default)]
pub struct MockSshExecutor {
    state: Arc<Mutex<MockSshState>>,
}

#[derive(Default)]
struct MockSshState {
    probe_error: Option<String>,
    next_output: Option<SshRawOutput>,
    recorded_commands: Vec<(String, String)>,
}

impl MockSshExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_probe_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.probe_error = err;
        }
    }

    pub fn set_next_output(&self, output: SshRawOutput) {
        if let Ok(mut guard) = self.state.lock() {
            guard.next_output = Some(output);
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
impl SshExecutor for MockSshExecutor {
    async fn test_connection(&self, profile: &SshProfile) -> AppResult<()> {
        let probe_error = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?
            .probe_error
            .clone();
        match probe_error {
            Some(msg) => Err(AppError::Ssh(format!(
                "Mock SSH connection error for {}: {msg}",
                profile.host
            ))),
            None => Ok(()),
        }
    }

    async fn run_command(
        &self,
        profile: &SshProfile,
        command: &str,
        _timeout: Duration,
    ) -> AppResult<SshRawOutput> {
        let mut guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        guard
            .recorded_commands
            .push((profile.host.clone(), command.to_string()));
        if let Some(output) = guard.next_output.take() {
            return Ok(output);
        }
        Ok(SshRawOutput {
            exit_code: 0,
            stdout: format!("mock-ssh({})> {command}\nok\n", profile.host),
            stderr: String::new(),
            duration_ms: 12,
        })
    }
}

