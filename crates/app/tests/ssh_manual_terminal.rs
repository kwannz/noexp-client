//! SSH-01-UI: the remote terminal (`execute_ssh_command`) obeys the conversation it runs for.
//! Driven against a temporary loopback sshd and a real SQLite file.
#![cfg(unix)]

#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

use std::{path::Path, sync::Arc};

use app::AppContext;
use drivers::EgoLiteDriver;
use kernel::{EventSink, PermissionMode, SshExecRequest};
use local_sshd::LocalSshd;
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

fn context(dir: &Path, server: &LocalSshd) -> AppContext {
    let store = Arc::new(SqliteStore::open_with_secret_mode(dir.join("manual.db"), SecretBackendMode::File).unwrap());
    AppContext::with_ports_and_dirs(
        store, Arc::new(HttpModelClient::production().expect("HTTP transport")), Arc::new(EgoLiteDriver::default()),
        Arc::new(server.executor()), dir.join("palaces"), dir,
    )
    .unwrap()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

#[test]
fn plan_mode_conversation_cannot_run_mutating_commands_from_the_remote_terminal() {
    runtime().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let server = LocalSshd::start(dir.path());
        let ctx = context(dir.path(), &server);
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let mut host = server.host();
        host.read_only_mode = false;
        let saved = ctx.save_ssh_profile(&host, sink.as_ref()).await.unwrap();
        ctx.connect_ssh_profile(&saved.id, false, sink.as_ref()).await.unwrap();
        let conversation = ctx.store.create_conversation(Some("Plan on a server".into()), None, None).unwrap();
        ctx.set_conversation_permission(&conversation.id, PermissionMode::Plan).await.unwrap();

        let marker = dir.path().join("plan-mode-marker");
        let quoted = marker.to_string_lossy().replace('\'', "'\\''");
        let request = |command: String| SshExecRequest {
            conversation_id: Some(conversation.id.clone()), profile_id: saved.id.clone(), command,
        };
        let denied = ctx
            .execute_ssh_command(request(format!("touch '{quoted}'")), sink.as_ref())
            .await
            .expect_err("Plan mode is read-only on a server too");
        assert_eq!(denied.code(), "PRM-013", "{denied}");
        assert!(!marker.exists(), "the mutating command never reached the host");

        let read = ctx.execute_ssh_command(request("pwd".into()), sink.as_ref()).await.unwrap();
        assert_eq!(read.exit_code, 0, "read-only inspection stays allowed in Plan");

        ctx.set_conversation_permission(&conversation.id, PermissionMode::Collaborate).await.unwrap();
        let written = ctx.execute_ssh_command(request(format!("touch '{quoted}'")), sink.as_ref()).await.unwrap();
        assert_eq!(written.exit_code, 0);
        assert!(marker.exists(), "Collaborate runs the same command");

        let missing = ctx
            .execute_ssh_command(SshExecRequest { conversation_id: Some("no-such-conversation".into()), profile_id: saved.id.clone(), command: "pwd".into() }, sink.as_ref())
            .await
            .expect_err("an unknown conversation is an error, not a default mode");
        assert!(matches!(missing, kernel::AppError::NotFound(_)), "{missing}");
        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref()).await.unwrap();
    });
}
