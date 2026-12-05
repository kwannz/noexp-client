//! Card 4.2 (M14) TDD tests: per-page allocation (`newPage`), page-cap queuing,
//! concurrent execution across distinct pages in the same space, and `close_page`.

#![cfg(unix)]

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use drivers::{EgoLiteConfig, EgoLiteDriver};
use kernel::{BrowserAction, BrowserDriver};
use tempfile::tempdir;

#[cfg(unix)]
#[tokio::test]
async fn m14_per_page_allocation_parallel_execution_and_page_cap_queuing() {
    let dir = tempdir().expect("tempdir");
    let ego_peer = dir.path().join("ego-peer-pages.sh");
    let counter_file = dir.path().join("page_counter.txt");
    let log_file = dir.path().join("ops.log");
    fs::write(&counter_file, "1").expect("seed counter");

    let script = format!(
        r#"#!/bin/sh
STDIN_DATA=$(cat)
if [ "$1" = "--version" ]; then
  echo "ego-browser 0.6.4.23"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "NOEXP_OP:NEW_PAGE"; then
  # Atomic increment using mkdir spinlock
  LOCK="{dir}/cnt.lock"
  while ! mkdir "$LOCK" 2>/dev/null; do :; done
  CUR=$(cat "{cnt}")
  NEXT=$((CUR + 1))
  echo "$NEXT" > "{cnt}"
  rmdir "$LOCK"
  LABEL="p${{NEXT}}"
  echo "NEW_PAGE:$LABEL" >> "{log}"
  printf '%s\n' "__NOEXP_EGO_RESULT__:{{\"taskSpaceId\":55,\"pageLabel\":\"$LABEL\"}}"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "NOEXP_OP:CLOSE_PAGE"; then
  LABEL=$(echo "$STDIN_DATA" | sed -n 's/.*"pageLabel":"\([^"]*\)".*/\1/p')
  echo "CLOSE_PAGE:$LABEL" >> "{log}"
  printf '%s\n' "__NOEXP_EGO_RESULT__:{{\"closed\":true,\"pageLabel\":\"$LABEL\"}}"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "task.finish"; then
  echo "FINISH" >> "{log}"
  exit 0
fi
LABEL=$(echo "$STDIN_DATA" | sed -n 's/.*"preferredPageLabel":"\([^"]*\)".*/\1/p')
echo "RUN_START:$LABEL" >> "{log}"
sleep 0.18
echo "RUN_END:$LABEL" >> "{log}"
printf '%s\n' "__NOEXP_EGO_RESULT__:{{\"taskSpaceId\":55,\"pageLabel\":\"$LABEL\",\"url\":\"https://site.example/$LABEL\",\"title\":\"Page $LABEL\",\"snapshot\":\"content $LABEL\",\"screenshotBase64\":null,\"stepLogs\":[\"navigate: https://site.example/$LABEL\"],\"requestedMaxChars\":null,\"ownership\":\"agent\",\"userTookOver\":false,\"tabUrls\":[\"https://site.example/$LABEL\"]}}"
"#,
        dir = dir.path().display(),
        cnt = counter_file.display(),
        log = log_file.display()
    );
    fs::write(&ego_peer, script).expect("write ego peer");
    fs::set_permissions(&ego_peer, fs::Permissions::from_mode(0o755)).expect("chmod");

    let driver = EgoLiteDriver::new(EgoLiteConfig {
        binary_path: Some(ego_peer),
        max_pages_per_space: 2,
        timeout_ms: 5_000,
        ..EgoLiteConfig::default()
    });

    let space = driver
        .allocate_space(Some("conv-par".to_string()))
        .await
        .expect("alloc space");

    // 1. Allocate 2 pages (hits cap = 2).
    let p_a = driver
        .allocate_page(&space.space_id)
        .await
        .expect("alloc p_a");
    let p_b = driver
        .allocate_page(&space.space_id)
        .await
        .expect("alloc p_b");
    assert_ne!(p_a, p_b);

    // 2. 3rd allocate_page MUST queue until one page closes!
    let d_wait = driver.clone();
    let sid_wait = space.space_id.clone();
    let queued = tokio::spawn(async move { d_wait.allocate_page(&sid_wait).await });
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        !queued.is_finished(),
        "M14: 3rd allocate_page must queue while max_pages_per_space=2 is full"
    );

    // 3. Execute on p_a and p_b concurrently inside the SAME space -> MUST overlap!
    let actions_a = [BrowserAction::Navigate {
        url: "https://site.example/a".to_string(),
    }];
    let actions_b = [BrowserAction::Navigate {
        url: "https://site.example/b".to_string(),
    }];
    let started = Instant::now();
    let (res_a, res_b) = tokio::join!(
        driver.execute_compound_actions_on_page(
            &space.space_id,
            Some(&p_a),
            &actions_a,
            false,
            false
        ),
        driver.execute_compound_actions_on_page(
            &space.space_id,
            Some(&p_b),
            &actions_b,
            false,
            false
        )
    );
    let elapsed = started.elapsed();
    assert!(res_a.is_ok(), "p_a failed: {res_a:?}");
    assert!(res_b.is_ok(), "p_b failed: {res_b:?}");
    assert!(
        elapsed < Duration::from_millis(330),
        "M14: two 180ms page calls in same space must run in parallel (elapsed={elapsed:?})"
    );

    // 4. Closing p_a unblocks the queued 3rd allocate_page immediately!
    assert!(driver
        .close_page(&space.space_id, &p_a)
        .await
        .expect("close p_a"));
    let p_c = tokio::time::timeout(Duration::from_secs(2), queued)
        .await
        .expect("queued alloc must unblock")
        .expect("join")
        .expect("alloc p_c");
    assert_ne!(p_c, p_b);

    assert!(driver
        .close_page(&space.space_id, &p_b)
        .await
        .expect("close p_b"));
    assert!(driver
        .close_page(&space.space_id, &p_c)
        .await
        .expect("close p_c"));
    let ops = fs::read_to_string(&log_file).expect("read log");
    assert!(
        ops.contains("CLOSE_PAGE:"),
        "close_page must run page.close()"
    );
}
