//! Card 4.1 (M14) TDD tests: default no-screenshot, idle reclaim skips user-controlled
//! spaces, merged preamble (`page.info()`, single `tabs()`), process timeout > step timeout,
//! post-timeout state probe, and `[ego-browser:notice]` surfacing.

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use drivers::{build_compound_script, EgoLiteConfig, EgoLiteDriver};
use kernel::{BrowserAction, BrowserDriver, BrowserSpaceStatus};
use tempfile::tempdir;

#[test]
fn m14_default_config_disables_automatic_screenshot() {
    let cfg = EgoLiteConfig::default();
    assert!(
        !cfg.capture_screenshot,
        "M14: default EgoLiteConfig must not capture screenshots unless explicitly requested"
    );
}

#[test]
fn m14_compound_script_merges_preamble_with_page_info_single_tabs_and_bounded_step_timeout() {
    let script = build_compound_script(
        Some(42),
        "noexp-test",
        "p1",
        &[
            BrowserAction::Fill {
                selector: "#q".to_string(),
                value: "rust".to_string(),
            },
            BrowserAction::Click {
                selector: "button[type=submit]".to_string(),
            },
        ],
        false,
        30_000,
    )
    .expect("build compound script");

    assert!(
        script.contains("page.info()"),
        "M14: compound script must merge url/title via page.info()"
    );
    assert!(
        !script.contains("await page.url()") && !script.contains("await page.title()"),
        "M14: compound script must not make separate page.url() + page.title() calls"
    );
    let tabs_calls = script.matches("task.tabs()").count();
    assert!(
        tabs_calls <= 1,
        "M14: compound script must call task.tabs() at most once, found {tabs_calls}"
    );
    // Extract embedded INPUT json and verify step timeout < process timeout (30_000).
    let first_line = script.lines().next().expect("INPUT line");
    let json_part = first_line
        .strip_prefix("const INPUT = ")
        .and_then(|s| s.strip_suffix(';'))
        .expect("INPUT JSON");
    let input_val: serde_json::Value = serde_json::from_str(json_part).expect("parse INPUT");
    let step_timeout = input_val["timeoutMs"].as_u64().expect("timeoutMs");
    assert!(
        step_timeout < 30_000,
        "M14: inner step timeout ({step_timeout}ms) must be strictly less than process timeout (30000ms)"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn m14_reclaim_skips_user_controlled_spaces_parses_notice_and_probes_after_timeout() {
    let dir = tempdir().expect("tempdir");
    let fake_bin = dir.path().join("fake-ego-m14.sh");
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
    fs::write(&fake_bin, script).expect("write fake bin");
    fs::set_permissions(&fake_bin, fs::Permissions::from_mode(0o755)).expect("chmod");

    let driver = EgoLiteDriver::new(EgoLiteConfig {
        binary_path: Some(fake_bin),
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
    let s1_state = spaces.iter().find(|s| s.space_id == s1.space_id).expect("s1");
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
    assert_eq!(reclaimed, 1, "only idle agent/unowned space s3 should be reclaimed");
    let remaining = driver.list_spaces().await.expect("list remaining");
    let ids: Vec<&str> = remaining.iter().map(|s| s.space_id.as_str()).collect();
    assert!(ids.contains(&s1.space_id.as_str()), "HandedOff space must not be reclaimed");
    assert!(ids.contains(&s2.space_id.as_str()), "User-controlled space must not be reclaimed");
    assert!(!ids.contains(&s3.space_id.as_str()), "Stale idle space s3 must be reclaimed");
}
