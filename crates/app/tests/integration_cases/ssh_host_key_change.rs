//! 职责：`crates/app` 集成测试用例模块 `ssh_host_key_change`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! SSH-01: a changed host fingerprint is refused with a coded error and is trusted again only
//! after the user re-confirms the new fingerprint through the unified ask.
//!
//! Runs against a real `/usr/sbin/sshd` on loopback whose host key is regenerated between
//! connections. `known_hosts` lives in the fixture's temporary directory.

use std::{fs, process::Command, sync::Arc, time::Duration};

use crate::local_sshd::LocalSshd;
use app::AppContext;
use drivers::EgoLiteDriver;
use kernel::{AskKind, AskRequest, EventSink};
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

fn fingerprint_of(public_key: &std::path::Path) -> String {
    let out = Command::new("ssh-keygen")
        .args(["-l", "-E", "sha256", "-f"])
        .arg(public_key)
        .output()
        .expect("ssh-keygen -l");
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .to_string()
}

async fn next_trust_ask(ctx: &AppContext) -> AskRequest {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(ask) = ctx
                .list_pending_asks()
                .into_iter()
                .find(|a| a.kind == AskKind::TrustHost)
            {
                return ask;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("a TrustHost ask for the changed key")
}

#[test]
fn changed_host_key_is_refused_with_a_coded_error_until_the_new_fingerprint_is_reconfirmed() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let mut server = LocalSshd::start(dir.path());
        let store = Arc::new(
            SqliteStore::open_with_secret_mode(
                dir.path().join("hostkey.db"),
                SecretBackendMode::File,
            )
            .unwrap(),
        );
        let ctx = AppContext::with_ports_and_dirs(
            store,
            HttpModelClient::production().expect("HTTP transport"),
            Arc::new(EgoLiteDriver::default()),
            Arc::new(server.executor()),
            dir.path().join("palaces"),
            dir.path(),
        )
        .unwrap();
        let sink: Arc<dyn EventSink> = Arc::new(|_| {});
        let saved = ctx
            .save_ssh_profile(&server.host(), sink.as_ref())
            .await
            .unwrap();
        ctx.connect_ssh_profile(&saved.id, true, sink.as_ref())
            .await
            .expect("first connect with the trusted key");
        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref())
            .await
            .unwrap();

        let old_fingerprint = fingerprint_of(&dir.path().join("host_ed25519.pub"));
        server.rotate_host_key();
        let new_fingerprint = fingerprint_of(&dir.path().join("host_ed25519.pub"));
        assert_ne!(old_fingerprint, new_fingerprint);
        let before = fs::read(server.known_hosts()).unwrap();

        // Deny: the connection fails with the changed-key code and known_hosts is untouched.
        let denier = {
            let ctx = ctx.clone();
            let sink = Arc::clone(&sink);
            tokio::spawn(async move {
                let ask = next_trust_ask(&ctx).await;
                let shown = format!(
                    "{} {} {:?}",
                    ask.summary, ask.why_asked, ask.matched_snippet
                );
                ctx.resolve_ask_with_decision(&ask.request_id, false, None, None, sink.as_ref())
                    .unwrap();
                shown
            })
        };
        let err = ctx
            .connect_ssh_profile(&saved.id, true, sink.as_ref())
            .await
            .expect_err("changed key must not connect");
        let shown = denier.await.unwrap();
        assert_eq!(err.code(), "SSH-032", "{err}");
        assert!(
            shown.contains(&new_fingerprint) && shown.contains(&old_fingerprint),
            "ask must show both fingerprints: {shown}"
        );
        assert!(shown.to_lowercase().contains("changed"), "{shown}");
        assert_eq!(
            fs::read(server.known_hosts()).unwrap(),
            before,
            "a refused key must not touch known_hosts"
        );

        // Approve: the old line is replaced by the new key and the connection succeeds.
        let approver = {
            let ctx = ctx.clone();
            let sink = Arc::clone(&sink);
            tokio::spawn(async move {
                let ask = next_trust_ask(&ctx).await;
                ctx.resolve_ask_with_decision(&ask.request_id, true, None, None, sink.as_ref())
                    .unwrap();
            })
        };
        ctx.connect_ssh_profile(&saved.id, true, sink.as_ref())
            .await
            .expect("connect after re-confirmation");
        approver.await.unwrap();
        let after = fs::read_to_string(server.known_hosts()).unwrap();
        let new_key = fs::read_to_string(dir.path().join("host_ed25519.pub")).unwrap();
        let new_material = new_key.split_whitespace().nth(1).unwrap();
        let old_text = String::from_utf8(before).unwrap();
        let old_material = old_text.split_whitespace().nth(2).unwrap();
        assert!(after.contains(new_material), "{after}");
        assert!(
            !after.contains(old_material),
            "the changed key must replace the old line: {after}"
        );
        ctx.disconnect_ssh_profile(&saved.id, sink.as_ref())
            .await
            .unwrap();
    });
}
