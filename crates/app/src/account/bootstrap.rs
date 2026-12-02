//! NC-CL-06: persists a stable device identity before requesting its key, then replaces only
//! this gateway's key after the server returned an active App Key. Secret I/O stays off async
//! executor threads. The caller holds the account operation lock across this whole operation.
use std::sync::Arc;

use kernel::{AppError, AppResult, ErrorClass, Secret, ACCOUNT_SAVE_FAILED};
use net::account::AccountClient;
use store::SqliteStore;

fn storage_failure(cause: &str) -> AppError {
    tracing::error!(
        code = ACCOUNT_SAVE_FAILED,
        cause,
        "The device App Key or identity could not be saved"
    );
    AppError::coded(
        ACCOUNT_SAVE_FAILED,
        ErrorClass::UserFixable,
        "Device setup could not be saved; check secure storage and try signing in again",
    )
}

pub(crate) async fn bootstrap_complete(
    client: &AccountClient,
    access_token: &Secret,
    store: Arc<SqliteStore>,
    device_name: &str,
) -> AppResult<()> {
    let identity_store = Arc::clone(&store);
    let device_id = tokio::task::spawn_blocking(move || identity_store.ensure_gateway_device_id())
        .await
        .map_err(|_| storage_failure("device identity task stopped"))?
        .map_err(|err| storage_failure(err.code()))?;
    let key = client
        .bootstrap(access_token, &device_id, device_name)
        .await?;
    tokio::task::spawn_blocking(move || store.save_gateway_app_key(&key))
        .await
        .map_err(|_| storage_failure("App Key save task stopped"))?
        .map_err(|err| storage_failure(err.code()))
}

#[cfg(test)]
#[path = "../../../../tests/support/responses.rs"]
mod responses;

#[cfg(test)]
mod tests {
    use super::*;
    use net::HttpModelClient;
    use serde_json::json;
    use store::SecretBackendMode;
    use tokio::net::TcpListener;

    async fn run_bootstrap(status: &str, store: Arc<SqliteStore>) -> AppResult<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = HttpModelClient::for_loopback(listener.local_addr().unwrap())
            .unwrap()
            .account_client();
        let status = status.to_string();
        let peer = tokio::spawn(async move {
            let (socket, request) = responses::read(&listener).await;
            assert_eq!(request.line, "POST /api/v1/client/bootstrap HTTP/1.1");
            assert_eq!(request.body["device_name"], "Test machine");
            assert_eq!(request.body["device_id"].as_str().unwrap().len(), 22);
            let body = json!({"code":0,"data":{"api_key":{"key":"sk-test-active-device", "source":"app", "status":status}}});
            responses::reply(socket, "200 OK", "application/json", &body.to_string()).await;
        });
        let result = bootstrap_complete(
            &client,
            &Secret::new("app_at_test_current"),
            store,
            "Test machine",
        )
        .await;
        peer.await.unwrap();
        result
    }

    #[test]
    fn bootstrap_failure_preserves_manual_key_and_success_replaces_only_after_response() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("app.db");
                let store = Arc::new(
                    SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).unwrap(),
                );
                let config = store.get_config().unwrap();
                store
                    .save_config(&kernel::GlobalConfig {
                        api_key: "sk-test-original-manual".into(),
                        ..config
                    })
                    .unwrap();
                assert_eq!(
                    run_bootstrap("disabled", Arc::clone(&store))
                        .await
                        .unwrap_err()
                        .code(),
                    "ACC-033"
                );
                assert_eq!(
                    store.get_config().unwrap().api_key,
                    "sk-test-original-manual"
                );
                let device_id = store.ensure_gateway_device_id().unwrap();
                run_bootstrap("active", Arc::clone(&store)).await.unwrap();
                assert_eq!(store.get_config().unwrap().api_key, "sk-test-active-device");
                assert_eq!(store.gateway_key_source().unwrap().as_deref(), Some("app"));
                assert_eq!(store.ensure_gateway_device_id().unwrap(), device_id);
                drop(store);
                let reopened =
                    SqliteStore::open_with_secret_mode(&path, SecretBackendMode::File).unwrap();
                assert_eq!(
                    reopened.get_config().unwrap().api_key,
                    "sk-test-active-device"
                );
                assert_eq!(reopened.ensure_gateway_device_id().unwrap(), device_id);
            });
    }
}
