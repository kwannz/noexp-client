//! 职责：验证 NC-CL-08-READ-01 / STO-NO-KEYCHAIN-01 的真实凭据文件读取失败。
//! 边界与依赖：通过 AppContext、临时文件和真实环回账户协议驱动状态、登录及刷新。
//! 核心不变量：保留存储错误码，不误报保存失败、不修改坏文件、不发起网关请求。
use super::*;

#[test]
fn an_unreadable_secret_entry_reports_its_storage_code_not_a_save_failure() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let peer = AccountGatewayPeer::start().await;
        let secret_path = dir.path().join(store::secrets::SECRET_FILE_NAME);
        std::fs::write(&secret_path, "{broken").unwrap();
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
        assert_eq!(std::fs::read_to_string(secret_path).unwrap(), "{broken");
    });
}
