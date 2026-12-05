// `ego-peer-*` scripts stand in for the external `ego-browser` program, which tests cannot
// rely on being installed. Each one is a real executable that reads the driver's compound
// script on stdin and answers with the real `__NOEXP_EGO_RESULT__:` framing over real pipes;
// `EgoLiteDriver` runs unchanged and does not know it is talking to a peer.
#[cfg(test)]
mod ego_unit_tests {
    #[cfg(unix)]
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use tempfile::tempdir;

    use crate::ego::ego_lite::{EgoLiteConfig, EgoLiteDriver, DEFAULT_SCRIPT_TIMEOUT_MS};
    use crate::ego::script::{build_compound_script_for_page, clean_and_truncate_snapshot};
    use crate::ego::BrowserDriver;
    #[cfg(unix)]
    use kernel::AppError;
    use kernel::{BrowserAction, BrowserSpaceStatus};

    // EGO-READY-01: captured from the real named 0.6.4.28 CLI before onboarding;
    // parse the real bytes rather than replacing the browser driver with a peer.
    #[test]
    fn ego_readiness_preserves_captured_onboarding_output() {
        let capture: serde_json::Value =
            serde_json::from_str(include_str!("onboarding-output.json")).unwrap();
        let stream = crate::ego::script::result_stream(
            capture["stdout"].as_str().unwrap().to_string(),
            capture["stderr"].as_str().unwrap().to_string(),
        );
        let error =
            crate::ego::script::parse_sentinel_json::<serde_json::Value>(&stream).unwrap_err();
        assert_eq!(error.code(), "BRW-051", "{error}");
    }

    fn real_node_binary() -> std::path::PathBuf {
        let output = std::process::Command::new("node")
            .args(["-p", "process.execPath"])
            .output()
            .expect("installed real Node runtime");
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ego_readiness_availability_does_not_trust_a_removed_binary() {
        let dir = tempdir().unwrap();
        let link = dir.path().join("explicit-browser-binary");
        std::os::unix::fs::symlink(real_node_binary(), &link).unwrap();
        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(link.clone()),
            ..EgoLiteConfig::test_isolated()
        });
        assert!(
            driver.is_available().await,
            "an explicitly installed executable offers the capability"
        );
        fs::remove_file(link).unwrap();
        assert!(
            !driver.is_available().await,
            "a cached version is not current binary availability"
        );
    }

    #[tokio::test]
    async fn ego_readiness_version_only_executable_is_not_a_connected_runtime() {
        // Real Node can answer --version, but does not speak the Ego CLI protocol.
        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(real_node_binary()),
            timeout_ms: 1500,
            ..EgoLiteConfig::test_isolated()
        });
        let error = driver
            .health_check()
            .await
            .expect_err("version alone cannot establish runtime readiness");
        assert_eq!(error.code(), "BRW-052", "{error}");
    }

    #[test]
    fn ego_readiness_probe_executes_constant_javascript_and_returns_its_nonce() {
        let nonce = uuid::Uuid::new_v4().to_string();
        let script = crate::ego::script::build_runtime_probe_script(&nonce).unwrap();
        let output = std::process::Command::new("node")
            .args(["--input-type=module", "-e", &script])
            .output()
            .expect("execute production probe in real Node");
        assert!(output.status.success());
        let stream = crate::ego::script::result_stream(
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        );
        let observed: String = crate::ego::script::parse_sentinel_json(&stream).unwrap();
        assert_eq!(observed, nonce);
        // Page text containing the setup wording remains ordinary framed content.
        let page_text = "Please complete the onboarding process first.";
        let framed = format!(
            "{}{}",
            crate::ego::script::RESULT_SENTINEL,
            serde_json::to_string(page_text).unwrap()
        );
        assert_eq!(
            crate::ego::script::parse_sentinel_json::<String>(&framed).unwrap(),
            page_text
        );
    }

    #[test]
    fn reads_framed_browser_result_from_either_process_stream() {
        for stream in ["stdout", "stderr"] {
            let output = std::process::Command::new("node")
                .args(["-e", "process.stdout.write('diagnostic\\n'); process[process.argv[1]].write('__NOEXP_EGO_RESULT__:' + JSON.stringify(process.argv[1]) + '\\n')", stream])
                .output().expect("run Node");
            assert!(output.status.success());
            let framed = crate::ego::script::result_stream(
                String::from_utf8(output.stdout).unwrap(),
                String::from_utf8(output.stderr).unwrap(),
            );
            let result: String = crate::ego::script::parse_sentinel_json(&framed).unwrap();
            assert_eq!(result, stream);
        }
    }

    #[tokio::test]
    async fn multi_space_allocation_isolation_and_stale_reclamation() {
        let driver = EgoLiteDriver::new(EgoLiteConfig {
            stale_ttl: Duration::from_millis(30),
            max_spaces: 2,
            ..EgoLiteConfig::test_isolated()
        });

        let s1 = driver
            .allocate_space(Some("conv-1".to_string()))
            .await
            .expect("allocate space 1");
        let s2 = driver
            .allocate_space(Some("conv-2".to_string()))
            .await
            .expect("allocate space 2");

        assert_ne!(s1.space_id, s2.space_id);
        assert_eq!(driver.list_spaces().await.expect("list").len(), 2);

        // Mark s2 as awaiting approval so reclamation MUST protect it.
        driver
            .set_space_status(&s2.space_id, BrowserSpaceStatus::AwaitingApproval)
            .await
            .expect("set awaiting approval");

        tokio::time::sleep(Duration::from_millis(45)).await;

        let reclaimed = driver.reclaim_stale_spaces().await;
        assert_eq!(reclaimed, 1);

        let remaining = driver.list_spaces().await.expect("list after reclaim");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].space_id, s2.space_id);
        assert_eq!(remaining[0].status, BrowserSpaceStatus::AwaitingApproval);

        // Release remaining space cleanly; a second release reports that nothing was released.
        assert!(driver.release_space(&s2.space_id).await.expect("release"));
        assert!(!driver
            .release_space(&s2.space_id)
            .await
            .expect("release twice"));
    }

    #[test]
    fn snapshot_cleaner_handles_whitespace_and_utf8_truncation() {
        let noisy = "\n\n  heading \"Prism 中文\"   \n\n\n\n  button \"Search\"  \n\n";
        let cleaned = clean_and_truncate_snapshot(noisy, 500);
        assert_eq!(cleaned, "  heading \"Prism 中文\"\n\n  button \"Search\"");

        let long_cjk = "人工智能浏览器工作区".repeat(40);
        let truncated = clean_and_truncate_snapshot(&long_cjk, 80);
        assert!(truncated.ends_with("...[snapshot truncated]"));
        assert!(truncated.chars().count() <= 80);
    }

    #[tokio::test]
    async fn ego_lite_driver_reports_typed_error_when_binary_unavailable() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("nonexistent-ego-browser");
        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(missing),
            ..EgoLiteConfig::default()
        });

        let space = driver.allocate_space(None).await.expect("allocate space");
        let err = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Navigate {
                    url: "https://example.com".to_string(),
                }],
                false,
            )
            .await
            .expect_err("should fail cleanly");

        assert_eq!(
            (err.code(), err.class()),
            ("BRW-001", kernel::ErrorClass::UserFixable),
            "{err}"
        );

        // Space status must be restored back to Idle after a failed execution.
        let spaces = driver.list_spaces().await.expect("list spaces");
        assert_eq!(spaces[0].status, BrowserSpaceStatus::Idle);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ego_lite_driver_subprocess_compound_protocol_and_cleanup() {
        let dir = tempdir().expect("tempdir");
        let ego_peer = dir.path().join("ego-peer-browser");
        let log_file = dir.path().join("invocations.log");

        let script = format!(
            r#"#!/bin/sh
    echo "ARGS:$*" >> "{log}"
    STDIN_DATA=$(cat)
    if echo "$STDIN_DATA" | grep -q "task.finish"; then
      echo "FINISHED" >> "{log}"
      exit 0
    fi
    echo "[ego-browser:notice] optional notice line"
    printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":42,"pageLabel":"p1","url":"https://example.com/docs","title":"Example Docs","snapshot":"heading \"Example Docs\"\n\n\nlink \"API\"","screenshotBase64":null,"stepLogs":["navigate: https://example.com/docs","snapshot: captured"],"requestedMaxChars":200}}'
    "#,
            log = log_file.display()
        );
        fs::write(&ego_peer, script).expect("write ego peer");
        let mut perms = fs::metadata(&ego_peer).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&ego_peer, perms).expect("chmod");

        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(ego_peer),
            server_name: Some("noexp-test".to_string()),
            ..EgoLiteConfig::default()
        });

        let space = driver
            .allocate_space(Some("conv-ego".to_string()))
            .await
            .expect("allocate");

        let result = driver
            .execute_compound_actions(
                &space.space_id,
                &[
                    BrowserAction::Navigate {
                        url: "https://example.com/docs".to_string(),
                    },
                    BrowserAction::Snapshot {
                        max_chars: Some(200),
                    },
                ],
                true,
            )
            .await
            .expect("execute via ego-browser protocol peer");

        assert_eq!(result.url, "https://example.com/docs");
        assert_eq!(result.title, "Example Docs");
        assert!(result.cleaned_up);
        assert!(result.semantic_snapshot.contains("Example Docs"));

        // Verify burn-after-reading cleared cached summary in pool.
        let listed = driver.list_spaces().await.expect("list");
        assert_eq!(listed.len(), 1);
        assert!(listed[0].last_snapshot_summary.is_none());

        // Release space should invoke task.finish({ keep: [] }) for numeric taskSpaceId 42.
        assert!(driver
            .release_space(&space.space_id)
            .await
            .expect("release"));

        let log_contents = fs::read_to_string(&log_file).expect("read log");
        assert!(log_contents.contains("--ego-server-name=noexp-test nodejs"));
        assert!(log_contents.contains("FINISHED"));
    }

    #[test]
    fn default_config_disables_screenshots_and_uses_strictly_bounded_step_timeout() {
        let cfg = EgoLiteConfig::default();
        assert!(!cfg.capture_screenshot);
        assert_eq!(cfg.timeout_ms, DEFAULT_SCRIPT_TIMEOUT_MS);
        assert_eq!(cfg.timeout_ms, 30_000);

        let script = build_compound_script_for_page(
            None,
            "noexp-test",
            None,
            "p1",
            &[
                BrowserAction::Navigate {
                    url: "https://example.com".to_string(),
                },
                BrowserAction::Snapshot {
                    max_chars: Some(400),
                },
            ],
            cfg.capture_screenshot,
            false,
            cfg.timeout_ms,
        )
        .expect("build script");
        assert!(script.contains("\"captureScreenshot\":false"));
        assert!(script.contains("\"timeoutMs\":25000"));
        assert!(!script.contains("withEvalTimeout"));
        assert!(!script.contains("eval_js"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ego_lite_driver_screenshot_cleanup_and_timeout() {
        let dir = tempdir().expect("tempdir");

        // 1. screenshot retention / burn-after-reading cleanup
        let ego_peer = dir.path().join("ego-peer-health-shot");
        let script = r#"#!/bin/sh
    if [ "$1" = "--version" ]; then
      echo "ego-browser 0.6.3.17"
      echo "  chromium 156.0.8078.96"
      exit 0
    fi
    cat >/dev/null
    printf '%s\n' '__NOEXP_EGO_RESULT__:{"taskSpaceId":7,"pageLabel":"p1","url":"https://example.com","title":"Example","snapshot":"heading \"Example\"","screenshotBase64":"aW1hZ2UtZGF0YQ==","stepLogs":["navigate: https://example.com"],"requestedMaxChars":null}'
    "#;
        fs::write(&ego_peer, script).expect("write ego peer");
        let mut perms = fs::metadata(&ego_peer).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&ego_peer, perms).expect("chmod");

        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(ego_peer),
            ..EgoLiteConfig::default()
        });

        let space = driver.allocate_space(None).await.expect("allocate");

        // task_done_cleanup = false -> screenshot & summary cached on space state
        let r1 = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Navigate {
                    url: "https://example.com".to_string(),
                }],
                false,
            )
            .await
            .expect("round 1");
        assert_eq!(r1.screenshot_base64.as_deref(), Some("aW1hZ2UtZGF0YQ=="));
        let listed_r1 = driver.list_spaces().await.expect("list r1");
        assert_eq!(
            listed_r1[0].screenshot_base64.as_deref(),
            Some("aW1hZ2UtZGF0YQ==")
        );
        assert!(listed_r1[0].last_snapshot_summary.is_some());

        // task_done_cleanup = true -> screenshot still returned in result, cleared from space state
        let r2 = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Snapshot { max_chars: None }],
                true,
            )
            .await
            .expect("round 2");
        assert!(r2.cleaned_up);
        assert_eq!(r2.screenshot_base64.as_deref(), Some("aW1hZ2UtZGF0YQ=="));
        let listed_r2 = driver.list_spaces().await.expect("list r2");
        assert!(listed_r2[0].screenshot_base64.is_none());
        assert!(listed_r2[0].last_snapshot_summary.is_none());

        // 2. Bounded timeout_ms aborts hung subprocess and restores Idle status
        let slow_bin = dir.path().join("ego-peer-slow");
        let slow_script = "#!/bin/sh\ncat >/dev/null\nsleep 5\n";
        fs::write(&slow_bin, slow_script).expect("write slow ego peer");
        let mut slow_perms = fs::metadata(&slow_bin).expect("slow meta").permissions();
        slow_perms.set_mode(0o755);
        fs::set_permissions(&slow_bin, slow_perms).expect("chmod slow");

        let slow_driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(slow_bin),
            timeout_ms: 150,
            ..EgoLiteConfig::default()
        });
        let slow_space = slow_driver.allocate_space(None).await.expect("slow alloc");
        let timeout_err = slow_driver
            .execute_compound_actions(
                &slow_space.space_id,
                &[BrowserAction::Snapshot { max_chars: None }],
                false,
            )
            .await
            .expect_err("must time out");
        assert!(matches!(timeout_err, AppError::Browser(ref msg) if msg.contains("timed out")));

        let slow_spaces = slow_driver.list_spaces().await.expect("list slow");
        assert_eq!(slow_spaces[0].status, BrowserSpaceStatus::Idle);
    }

    #[tokio::test]
    async fn eval_js_action_is_rejected_and_script_never_contains_eval() {
        // Arbitrary script execution must be rejected at the serde deserialization boundary.
        let raw_action_err = serde_json::from_str::<BrowserAction>(
            r#"{"type":"eval_js","script":"document.cookie"}"#,
        )
        .expect_err("BrowserAction must reject unknown eval_js variant at deserialization");
        assert!(
            raw_action_err.to_string().contains("eval_js"),
            "deserialization error should identify rejected variant: {raw_action_err}"
        );

        let raw_req_err = serde_json::from_str::<kernel::BrowserExecRequest>(
            r#"{"spaceId":"sp-1","actions":[{"type":"eval_js","script":"alert(1)"}]}"#,
        )
        .expect_err("BrowserExecRequest must reject eval_js at deserialization");
        assert!(raw_req_err.to_string().contains("eval_js"));

        let valid_script = build_compound_script_for_page(
            None,
            "sec-test",
            None,
            "p1",
            &[
                BrowserAction::Navigate {
                    url: "https://example.com".to_string(),
                },
                BrowserAction::Snapshot {
                    max_chars: Some(500),
                },
            ],
            false,
            false,
            5_000,
        )
        .expect("valid actions should build script");
        assert!(
            !valid_script.contains("eval_js"),
            "generated script must not contain eval_js branch"
        );
        assert!(
            !valid_script.contains("(0, eval)"),
            "generated script must not contain direct eval"
        );
        assert!(
            !valid_script.contains("page.evaluate"),
            "generated script must not invoke page.evaluate"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn r09_ownership_handoff_takeover_user_takeover_profiles_and_cancel_active() {
        use std::time::Instant;

        use kernel::BrowserControlState;

        let dir = tempdir().expect("tempdir");
        let ego_peer = dir.path().join("ego-peer-state-machine");
        let log_file = dir.path().join("ego_sm.log");
        let user_mode_flag = dir.path().join("user_took_over.flag");

        let script = format!(
            r#"#!/bin/sh
STDIN_DATA=$(cat)
if [ "$1" = "--version" ]; then
  echo "ego-browser 0.6.3"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "profiles === \"function\""; then
  echo "OP:PROFILES" >> "{log}"
  printf '%s\n' '__NOEXP_EGO_RESULT__:{{"profiles":[{{"id":"default","name":"Default","isDefault":true}},{{"id":"clean","name":"Isolated Clean","isDefault":false}}]}}'
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "task.finish"; then
  echo "OP:FINISH" >> "{log}"
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "task.handOff()"; then
  echo "OP:HANDOFF" >> "{log}"
  printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":88,"url":"https://login.example.com/2fa","ownership":"agentDelegatedToUser"}}'
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "takeOverTaskSpace(88)"; then
  echo "OP:TAKEOVER" >> "{log}"
  printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":88,"url":"https://app.example.com/dashboard","title":"Dashboard","ownership":"agent"}}'
  exit 0
fi
if echo "$STDIN_DATA" | grep -q "sleep-trigger"; then
  echo "OP:SLEEP" >> "{log}"
  exec sleep 30
fi
if echo "$STDIN_DATA" | grep -q '"profileId":"clean"'; then
  echo "OP:PROFILE_CLEAN" >> "{log}"
fi
if [ -f "{flag}" ]; then
  echo "OP:USER_TOOK_OVER" >> "{log}"
  printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":88,"pageLabel":"p1","url":"","title":"","snapshot":"","screenshotBase64":null,"stepLogs":["ownership: user took over TaskSpace"],"requestedMaxChars":null,"ownership":"user","userTookOver":true,"tabUrls":[]}}'
  exit 0
fi
echo "OP:RUN" >> "{log}"
printf '%s\n' '__NOEXP_EGO_RESULT__:{{"taskSpaceId":88,"pageLabel":"p1","url":"https://login.example.com/2fa","title":"2FA","snapshot":"Enter 2FA code","screenshotBase64":null,"stepLogs":["navigate: https://login.example.com/2fa"],"requestedMaxChars":null,"ownership":"agent","userTookOver":false,"tabUrls":["https://login.example.com/2fa","https://cdn.example.com/auth"]}}'
"#,
            log = log_file.display(),
            flag = user_mode_flag.display()
        );
        fs::write(&ego_peer, script).expect("write ego peer");
        fs::set_permissions(&ego_peer, fs::Permissions::from_mode(0o755)).expect("chmod");

        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(ego_peer),
            timeout_ms: 10_000,
            ..EgoLiteConfig::default()
        });

        // 2. list_profiles returns profiles
        let profiles = driver.list_profiles().await.expect("list profiles");
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[1].id, "clean");

        // 3. Allocate with isolated profileId & run
        let space = driver
            .allocate_space_with_profile(Some("conv-1".to_string()), Some("clean".to_string()))
            .await
            .expect("allocate with profile");
        let res = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Navigate {
                    url: "https://login.example.com/2fa".to_string(),
                }],
                false,
            )
            .await
            .expect("initial run");
        assert!(res
            .step_logs
            .iter()
            .any(|l| l == "tab_url: https://cdn.example.com/auth"));
        assert_eq!(
            driver.space_control_state(&space.space_id).await,
            Some(BrowserControlState::Agent)
        );

        // 4. HandOff delegates to user WITHOUT calling finish
        let handoff = driver
            .hand_off_space(&space.space_id, "2FA verification required")
            .await
            .expect("handOff");
        assert_eq!(handoff.url, "https://login.example.com/2fa");
        assert_eq!(
            driver.space_control_state(&space.space_id).await,
            Some(BrowserControlState::HandedOff)
        );
        let log_after_handoff = fs::read_to_string(&log_file).expect("read log");
        assert!(log_after_handoff.contains("OP:HANDOFF"));
        assert!(!log_after_handoff.contains("OP:FINISH"));

        // 4b. Attempting execute_compound_actions while HandedOff MUST be rejected (BRW-031)
        // without silently reclaiming control; compound script must never call takeOverTaskSpace.
        let handed_off_err = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Snapshot {
                    max_chars: Some(200),
                }],
                false,
            )
            .await
            .expect_err(
                "HandedOff space must reject compound actions until explicit take_over_space",
            );
        assert_eq!(handed_off_err.code(), "BRW-031");
        let log_after_blocked = fs::read_to_string(&log_file).expect("read log");
        assert!(
            !log_after_blocked.contains("OP:TAKEOVER"),
            "rejected HandedOff run must never call takeOverTaskSpace"
        );
        let compound_src = build_compound_script_for_page(
            Some(88),
            "noexp-test",
            None,
            "p1",
            &[BrowserAction::Snapshot {
                max_chars: Some(200),
            }],
            false,
            false,
            5_000,
        )
        .expect("build compound script");
        assert!(
            !compound_src.contains("takeOverTaskSpace"),
            "compound script must never silently invoke takeOverTaskSpace"
        );

        // 5. Next turn takeOverTaskSpace reclaims control
        let taken = driver
            .take_over_space(&space.space_id)
            .await
            .expect("takeOver");
        assert_eq!(taken.url, "https://app.example.com/dashboard");
        assert_eq!(
            driver.space_control_state(&space.space_id).await,
            Some(BrowserControlState::Agent)
        );

        // 6. User proactively took over -> returns BRW-030 without retrying or calling finish
        fs::write(&user_mode_flag, "1").expect("set user takeover flag");
        let takeover_err = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Snapshot { max_chars: None }],
                false,
            )
            .await
            .expect_err("user takeover must stop with BRW-030");
        assert_eq!(takeover_err.code(), "BRW-030");
        assert_eq!(
            driver.space_control_state(&space.space_id).await,
            Some(BrowserControlState::User)
        );
        fs::remove_file(&user_mode_flag).expect("clear flag");

        // 7. cancel_active kills running subprocess in < 1 second without calling finish
        let driver_c = driver.clone();
        let space_id_c = space.space_id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            let _cancelled = driver_c.cancel_active(&space_id_c).await;
        });
        let started = Instant::now();
        let cancel_err = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Navigate {
                    url: "https://sleep-trigger.example.com".to_string(),
                }],
                false,
            )
            .await
            .expect_err("cancelled execution must return Err(Cancelled)");
        assert!(matches!(cancel_err, AppError::Cancelled(_)));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "U-16: browser cancel_active took {:?}",
            started.elapsed()
        );

        // 8. Conversation deletion / finish_space closes noexp-created space via finish({ keep: [] })
        let released = driver.release_spaces_for_conversation("conv-1").await;
        assert_eq!(released, 1);
        let final_log = fs::read_to_string(&log_file).expect("read final log");
        assert!(final_log.contains("OP:PROFILE_CLEAN"));
        assert!(final_log.contains("OP:TAKEOVER"));
        assert!(final_log.contains("OP:FINISH"));
    }

    #[test]
    fn m14_compound_script_merges_preamble_with_page_info_single_tabs_and_bounded_step_timeout() {
        let script = build_compound_script_for_page(
            Some(42),
            "noexp-test",
            None,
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
}
