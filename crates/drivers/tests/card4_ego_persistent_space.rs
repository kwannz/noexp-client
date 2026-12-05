//! Card 4.1 (M14) TDD tests: default no-screenshot, idle reclaim skips user-controlled
//! spaces, post-timeout state probe, and `[ego-browser:notice]` surfacing. The merged-preamble
//! script checks live with the script builder in `src/ego/tests`.

#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::time::Duration;

use drivers::EgoLiteConfig;
#[cfg(unix)]
use drivers::EgoLiteDriver;
#[cfg(unix)]
use kernel::{BrowserAction, BrowserDriver, BrowserSpaceStatus};
#[cfg(unix)]
use tempfile::tempdir;

#[test]
fn m14_default_config_disables_automatic_screenshot() {
    let cfg = EgoLiteConfig::default();
    assert!(
        !cfg.capture_screenshot,
        "M14: default EgoLiteConfig must not capture screenshots unless explicitly requested"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn m14_reclaim_skips_user_controlled_spaces_parses_notice_and_probes_after_timeout() {
    let dir = tempdir().expect("tempdir");
    let ego_peer = dir.path().join("ego-peer-m14.sh");
    let log_file = dir.path().join("calls.log");
    let timeout_flag = dir.path().join("timeout.flag");

    let script = format!(
        r#"#!/bin/sh
STDIN_DATA=$(cat)
if [ "$1" = "--version" ]; then
  echo "ego-browser 0.6.4.23"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "task.finish"; then
  echo "OP:FINISH" >> "{log}"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "task.handOff()"; then
  echo "OP:HANDOFF" >> "{log}"
  printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":77,"url":"https://example.com/auth","ownership":"agentDelegatedToUser"}}'
  exit 0
fi
if [ -f "{timeout_flag}" ]; then
  echo "OP:TIMEOUT_SLEEP" >> "{log}"
  exec sleep 5
fi
if echo "$STDIN_DATA" | grep -q '"probeStateFirst":true'; then
  echo "OP:PROBED_FIRST" >> "{log}"
fi
if echo "$STDIN_DATA" | grep -q "user-takeover"; then
  echo "OP:USER_TAKEOVER" >> "{log}"
  printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":78,"pageLabel":"p1","url":"https://example.com","title":"User","snapshot":"","screenshotBase64":null,"stepLogs":[],"requestedMaxChars":null,"ownership":"user","userTookOver":true,"tabUrls":[]}}'
  exit 0
fi
echo "OP:RUN" >> "{log}"
echo "[ego-browser:notice] A newer Ego Lite version 0.7.0 is available. Run ego-browser upgrade." >&2
printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":77,"pageLabel":"p1","url":"https://example.com/home","title":"Home","snapshot":"Hello world","screenshotBase64":null,"stepLogs":["navigate: https://example.com/home"],"requestedMaxChars":null,"ownership":"agent","userTookOver":false,"tabUrls":["https://example.com/home"]}}'
"#,
        log = log_file.display(),
        timeout_flag = timeout_flag.display()
    );
    fs::write(&ego_peer, script).expect("write ego peer");
    fs::set_permissions(&ego_peer, fs::Permissions::from_mode(0o755)).expect("chmod");

    let driver = EgoLiteDriver::new(EgoLiteConfig {
        binary_path: Some(ego_peer),
        stale_ttl: Duration::from_millis(40),
        timeout_ms: 250,
        ..EgoLiteConfig::default()
    });

    // 1. Notice parsing surfaces on BrowserSpaceState & step_logs without failing.
    let s1 = driver
        .allocate_space(Some("conv-notice".to_string()))
        .await
        .expect("alloc s1");
    let r1 = driver
        .execute_compound_actions(
            &s1.space_id,
            &[BrowserAction::Navigate {
                url: "https://example.com/home".to_string(),
            }],
            false,
        )
        .await
        .expect("run 1");
    assert!(
        r1.step_logs
            .iter()
            .any(|l| l.contains("0.7.0") && l.contains("notice")),
        "M14: [ego-browser:notice] must be recorded in step_logs, got: {:?}",
        r1.step_logs
    );
    let spaces = driver.list_spaces().await.expect("list");
    let s1_state = spaces
        .iter()
        .find(|s| s.space_id == s1.space_id)
        .expect("s1");
    assert!(
        s1_state
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("0.7.0")),
        "M14: [ego-browser:notice] must surface on BrowserSpaceState.notice, got: {:?}",
        s1_state.notice
    );

    // 2. Timeout sets probe_state_first for the very next call.
    fs::write(&timeout_flag, "1").expect("set timeout flag");
    let err = driver
        .execute_compound_actions(
            &s1.space_id,
            &[BrowserAction::Snapshot { max_chars: None }],
            false,
        )
        .await
        .expect_err("must time out");
    assert!(
        err.to_string().to_lowercase().contains("timed out"),
        "expected timeout error, got: {err}"
    );
    fs::remove_file(&timeout_flag).expect("clear timeout flag");

    let _r2 = driver
        .execute_compound_actions(
            &s1.space_id,
            &[BrowserAction::Snapshot { max_chars: None }],
            false,
        )
        .await
        .expect("recovery run");
    let log_after_recovery = fs::read_to_string(&log_file).expect("read log");
    assert!(
        log_after_recovery.contains("OP:PROBED_FIRST"),
        "M14: call after timeout must read page state first (probeStateFirst=true)"
    );

    // 3. Reclaim skips both HandedOff and User-controlled spaces even when Idle + past stale_ttl.
    let _ho = driver
        .hand_off_space(&s1.space_id, "login")
        .await
        .expect("hand_off");
    let s2 = driver
        .allocate_space(Some("conv-user-ctrl".to_string()))
        .await
        .expect("alloc s2");
    let _user_err = driver
        .execute_compound_actions(
            &s2.space_id,
            &[BrowserAction::Navigate {
                url: "https://user-takeover.example.com".to_string(),
            }],
            false,
        )
        .await
        .expect_err("user takeover");
    let s3 = driver
        .allocate_space(Some("conv-idle".to_string()))
        .await
        .expect("alloc s3");

    // Force s1 status to Idle to prove control_state (HandedOff) ALSO protects it independently of status.
    driver
        .set_space_status(&s1.space_id, BrowserSpaceStatus::Idle)
        .await
        .expect("set idle");
    tokio::time::sleep(Duration::from_millis(60)).await;

    let reclaimed = driver.reclaim_stale_spaces().await;
    assert_eq!(
        reclaimed, 1,
        "only idle agent/unowned space s3 should be reclaimed"
    );
    let remaining = driver.list_spaces().await.expect("list remaining");
    let ids: Vec<&str> = remaining.iter().map(|s| s.space_id.as_str()).collect();
    assert!(
        ids.contains(&s1.space_id.as_str()),
        "HandedOff space must not be reclaimed"
    );
    assert!(
        ids.contains(&s2.space_id.as_str()),
        "User-controlled space must not be reclaimed"
    );
    assert!(
        !ids.contains(&s3.space_id.as_str()),
        "Stale idle space s3 must be reclaimed"
    );
}
