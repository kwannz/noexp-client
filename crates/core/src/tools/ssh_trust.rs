use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use crate::guard::{AskGate, AskOutcome};
use kernel::{
    AppResult, AskRequest, AskKind, EventSink, RiskCategory, RuleLayer,
};

/// Fingerprint challenge presented to the user via `AskGate(AskKind::TrustHost)`
/// before writing a first-time SSH host key to `known_hosts` (Section 6.2 & 6.8 / S-07).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyChallenge {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub known_hosts_line: String,
    /// Set when OpenSSH refused the host because its key CHANGED (SSH-01): the fingerprint
    /// stored in `known_hosts`, or a note saying it could not be read. `None` for first trust.
    pub previous_fingerprint: Option<String>,
}

/// Builds a Section 6.2 `AskRequest` (`AskKind::TrustHost`, `RuleLayer::Fixed`)
/// displaying the scanned SSH host fingerprint for explicit user confirmation.
pub fn build_trust_host_ask_request(
    conversation_id: &str,
    challenge: &HostKeyChallenge,
) -> AskRequest {
    let target = format!("{}:{}", challenge.host, challenge.port);
    let snippet = format!("{} {}", challenge.key_type, challenge.fingerprint);
    let (summary, why_asked, rule_id) = match challenge.previous_fingerprint.as_deref() {
        None => (
            format!("Trust unknown SSH host '{}' ({target}) with fingerprint {}", challenge.alias, challenge.fingerprint),
            format!(
                "First-time connection to SSH host '{}' ({target}). StrictHostKeyChecking=yes blocked automatic trust; verify the fingerprint ({snippet}) before adding it to known_hosts.",
                challenge.alias
            ),
            "floor_ssh_trust_host",
        ),
        Some(previous) => (
            format!(
                "SSH host '{}' ({target}) key CHANGED: was {previous}, now {}",
                challenge.alias, challenge.fingerprint
            ),
            format!(
                "The host key of '{}' ({target}) has changed since it was trusted ({previous}). This happens after a server reinstall, or when someone intercepts the connection. Replace the stored key with {snippet} only if the server owner confirms the new fingerprint.",
                challenge.alias
            ),
            "floor_ssh_host_key_changed",
        ),
    };

    AskRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: conversation_id.to_string(),
        space_id: None,
        kind: AskKind::TrustHost,
        category: RiskCategory::HighRiskSsh,
        summary,
        why_asked,
        rule_id: Some(rule_id.to_string()),
        rule_layer: Some(RuleLayer::Fixed),
        matched_snippet: Some(snippet.clone()),
        merged_items: Vec::new(),
        target_url: Some(format!("ssh://{target}")),
        actions_preview: vec![format!("trust-host {} -> {}", challenge.alias, snippet)],
        created_at: Utc::now().to_rfc3339(),
    }
}

/// Routes an unknown SSH host key through `AskGate(AskKind::TrustHost)` and invokes
/// `persist_fn` (writing to `known_hosts`) ONLY when the user explicitly approves (S-07).
pub async fn request_trust_host_and_persist<F>(
    gate: &AskGate,
    run_id: Option<&str>,
    conversation_id: &str,
    challenge: &HostKeyChallenge,
    cancel_rx: Option<&mut watch::Receiver<bool>>,
    sink: &dyn EventSink,
    persist_fn: F,
) -> AppResult<bool>
where
    F: FnOnce(&HostKeyChallenge) -> AppResult<()>,
{
    let req = build_trust_host_ask_request(conversation_id, challenge);
    match gate.ask_and_wait(run_id, req, cancel_rx, sink).await {
        AskOutcome::Approved { .. } => {
            persist_fn(challenge)?;
            Ok(true)
        }
        AskOutcome::Denied { error, .. } => Err(error),
        AskOutcome::Cancelled => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use kernel::{AppError, AskDecision, RunEvent};

    use super::*;

    fn sample_challenge() -> HostKeyChallenge {
        HostKeyChallenge {
            alias: "prod-api".to_string(),
            host: "10.0.1.20".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
            fingerprint: "SHA256:FakeHostKeyFingerprint1234567890".to_string(),
            known_hosts_line: "10.0.1.20 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFake".to_string(),
            previous_fingerprint: None,
        }
    }

    #[tokio::test]
    async fn s07_trust_host_ask_gate_never_persists_on_deny_and_persists_only_on_approve() {
        let gate = AskGate::new();
        let captured = Arc::new(Mutex::new(Vec::<RunEvent>::new()));
        let captured_c = Arc::clone(&captured);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            captured_c.lock().unwrap().push(ev);
        });

        let challenge = sample_challenge();

        // 1. Denied -> persist_fn MUST NOT be called!
        let persisted_on_deny = Arc::new(Mutex::new(false));
        let persisted_deny_c = Arc::clone(&persisted_on_deny);
        let gate_c = gate.clone();
        let sink_c = Arc::clone(&sink);
        let ch_c = challenge.clone();

        let deny_task = tokio::spawn(async move {
            request_trust_host_and_persist(
                &gate_c,
                Some("run-trust-1"),
                "conv-1",
                &ch_c,
                None,
                sink_c.as_ref(),
                move |_| {
                    *persisted_deny_c.lock().unwrap() = true;
                    Ok(())
                },
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        let pending = gate.list_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, AskKind::TrustHost);
        assert_eq!(pending[0].rule_layer, Some(RuleLayer::Fixed));
        assert!(pending[0]
            .matched_snippet
            .as_deref()
            .is_some_and(|s| s.contains("SHA256:FakeHostKeyFingerprint1234567890")));

        gate.resolve_with_decision(
            &pending[0].request_id,
            AskDecision::Deny {
                note: Some("Fingerprint mismatch".to_string()),
            },
        )
        .expect("deny trust");

        let err = deny_task
            .await
            .expect("join deny")
            .expect_err("denied trust must return ApprovalRejected");
        assert!(matches!(err, AppError::ApprovalRejected(_)));
        assert!(
            !*persisted_on_deny.lock().unwrap(),
            "S-07: denied host key MUST NEVER be written to known_hosts"
        );

        // 2. Approved -> persist_fn IS called with the exact verified challenge!
        let persisted_line = Arc::new(Mutex::new(Option::<String>::None));
        let persisted_line_c = Arc::clone(&persisted_line);
        let gate_c2 = gate.clone();
        let sink_c2 = Arc::clone(&sink);
        let ch_c2 = challenge.clone();

        let approve_task = tokio::spawn(async move {
            request_trust_host_and_persist(
                &gate_c2,
                Some("run-trust-2"),
                "conv-1",
                &ch_c2,
                None,
                sink_c2.as_ref(),
                move |ch| {
                    *persisted_line_c.lock().unwrap() = Some(ch.known_hosts_line.clone());
                    Ok(())
                },
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        let pending2 = gate.list_pending();
        assert_eq!(pending2.len(), 1);
        gate.resolve_with_decision(&pending2[0].request_id, AskDecision::ApproveOnce)
            .expect("approve trust");

        let ok = approve_task.await.expect("join approve").expect("approved");
        assert!(ok);
        assert_eq!(
            persisted_line.lock().unwrap().as_deref(),
            Some(challenge.known_hosts_line.as_str())
        );
    }
}
