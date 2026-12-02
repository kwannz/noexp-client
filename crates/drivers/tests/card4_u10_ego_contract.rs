//! Card 4 / U10 Opt-in Real-Process Ego Lite Contract Test (`NOEXP_EGO_CONTRACT_PROFILE`).
//!
//! - Skipped immediately in default `pnpm test` and default `bench` when
//!   `NOEXP_EGO_CONTRACT_PROFILE` is unset or empty — NEVER touches the user's daily profiles!
//! - When `NOEXP_EGO_CONTRACT_PROFILE=<profile_id>` is explicitly set (pointing to a dedicated
//!   `noexp-contract` profile created in Ego Lite), executes against the REAL `ego-browser` binary
//!   and a local `127.0.0.1` HTTP test server, verifying:
//!   1. `list_profiles()` finds the dedicated profile (refuses to run if absent).
//!   2. `allocate_space_with_profile` + `execute_compound_actions` navigates to the local server
//!      and returns real DOM snapshot text with `screenshot_base64 == None` (M14 default).
//!   3. `finish_space` cleanly closes the space on exit (even if an assertion fails).

use std::env;

use drivers::{EgoLiteConfig, EgoLiteDriver};
use kernel::{BrowserAction, BrowserDriver};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn spawn_local_contract_site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local HTTP");
    let addr = listener.local_addr().expect("local_addr");
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let body = "<!doctype html><html><head><title>noexp U10 Contract</title></head><body><main id=\"contract-body\">U10_CONTRACT_SENTINEL_OK</main></body></html>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    format!("http://{addr}/")
}

#[tokio::test]
async fn u10_opt_in_real_ego_lite_contract_against_dedicated_profile() {
    let profile_id = match env::var("NOEXP_EGO_CONTRACT_PROFILE") {
        Ok(val) if !val.trim().is_empty() => val.trim().to_string(),
        _ => {
            eprintln!(
                "[SKIP] U10 ego-lite contract test skipped: NOEXP_EGO_CONTRACT_PROFILE is not set (never touches user daily profiles)."
            );
            return;
        }
    };

    let site_url = spawn_local_contract_site().await;
    let driver = EgoLiteDriver::new(EgoLiteConfig::default());

    let profiles = driver
        .list_profiles()
        .await
        .expect("list_profiles via real ego-browser");
    assert!(
        profiles.iter().any(|p| p.id == profile_id || p.name == profile_id),
        "Refusing to run U10 contract test: profile '{profile_id}' not found in ego-browser profiles ({profiles:?}). Create dedicated 'noexp-contract' profile first."
    );

    let space = driver
        .allocate_space_with_profile(Some("conv-u10-contract".to_string()), Some(profile_id))
        .await
        .expect("allocate space with dedicated contract profile");
    let space_id = space.space_id.clone();

    let exec_res = driver
        .execute_compound_actions(
            &space_id,
            &[
                BrowserAction::Navigate {
                    url: site_url.clone(),
                },
                BrowserAction::Snapshot {
                    max_chars: Some(1600),
                },
            ],
            false,
        )
        .await;

    // Always finish the space before asserting exec_res so we never leak a TaskSpace on failure.
    let closed = driver
        .finish_space(&space_id)
        .await
        .expect("finish_space cleanup");
    assert!(closed, "finish_space must close the U10 contract space");

    let out = exec_res.expect("execute_compound_actions against local test server");
    assert!(
        out.semantic_snapshot.contains("U10_CONTRACT_SENTINEL_OK")
            || out.title.contains("noexp U10 Contract"),
        "Expected real local page content in snapshot/title, got title={:?} snapshot={:?}",
        out.title,
        out.semantic_snapshot
    );
    assert!(
        out.screenshot_base64.is_none(),
        "M14 default must not capture screenshots unless explicitly requested"
    );

    let remaining = driver
        .list_spaces()
        .await
        .expect("list_spaces after finish");
    assert!(
        !remaining.iter().any(|s| s.space_id == space_id),
        "Space {space_id} must be gone after finish_space"
    );
}
