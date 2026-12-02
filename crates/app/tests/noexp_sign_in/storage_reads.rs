//! NC-CL-08-READ-01: a secure-storage read failure keeps the store's own code; it is never
//! reported as a failed save (ACC-037), which signing in again could not fix.
use super::*;

#[test]
fn an_unreadable_secret_entry_reports_its_storage_code_not_a_save_failure() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        std::fs::write(
            dir.path().join(store::secrets::FALLBACK_SECRET_FILE_NAME),
            "{broken",
        )
        .unwrap();
        let ctx = open(dir.path(), &peer, None);
        let status = ctx
            .dispatch(
                serde_json::from_value(json!({"cmd": "noexp_account_status"})).unwrap(),
                ctx.broadcast_sink(),
            )
            .await
            .unwrap_err();
        assert_eq!(status.code(), "STO-026", "{status}");
        let (sink, _events) = sign_in_events();
        let started = ctx.dispatch(start_command(), sink).await.unwrap_err();
        assert_eq!(started.code(), "STO-026", "{started}");
        let refresh = invoke(&ctx, json!({"cmd":"noexp_account_refresh"}))
            .await
            .unwrap_err();
        assert_eq!(refresh.code(), "STO-026", "{refresh}");
        assert!(peer.requests().is_empty(), "nothing reached the gateway");
    });
}
