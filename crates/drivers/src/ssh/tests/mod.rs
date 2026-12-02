pub mod mock;

#[cfg(test)]
mod s06_tests {
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use kernel::{SshDriver, SshHostConfig, SshHostState};
    use tempfile::tempdir;

    use crate::ssh::{
        control_socket_path_for, parse_ssh_config_file, validate_ssh_alias, SystemSshExecutor,
        DEFAULT_SSH_SOCKET_DIR,
    };

    fn sample_host(alias: &str) -> SshHostConfig {
        SshHostConfig {
            id: format!("host-{alias}"),
            alias: alias.to_string(),
            label: alias.to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        }
    }

    #[test]
    fn s06_parses_ssh_config_aliases_with_includes_and_rejects_wildcards_and_options() {
        let dir = tempdir().expect("tempdir");
        let inc_dir = dir.path().join("config.d");
        fs::create_dir_all(&inc_dir).expect("mkdir config.d");

        fs::write(
            inc_dir.join("prod.conf"),
            "Host prod-api\n  HostName 10.0.1.20\n  User deploy\n  Port 2222\n",
        )
        .expect("write include");

        let cfg_path = dir.path().join("config");
        fs::write(
            &cfg_path,
            r#"
Include config.d/*.conf

# Wildcard & negated hosts must be ignored
Host * !bastion-hidden *.internal
    ServerAliveInterval 60

Host staging-box staging-ro
    HostName 192.168.50.10 # inline comment
    User ops
    Port 2200

Host -oProxyCommand=evil
    HostName 127.0.0.1
"#,
        )
        .expect("write ssh config");

        let aliases = parse_ssh_config_file(&cfg_path).expect("parse config");
        let names: Vec<&str> = aliases.iter().map(|a| a.alias.as_str()).collect();
        assert_eq!(names, vec!["prod-api", "staging-box", "staging-ro"]);

        assert_eq!(aliases[0].host_name.as_deref(), Some("10.0.1.20"));
        assert_eq!(aliases[0].user.as_deref(), Some("deploy"));
        assert_eq!(aliases[0].port, Some(2222));

        assert_eq!(aliases[1].host_name.as_deref(), Some("192.168.50.10"));
        assert_eq!(aliases[1].user.as_deref(), Some("ops"));
        assert_eq!(aliases[1].port, Some(2200));

        // Alias validator rejects leading dash and shell metacharacters.
        assert!(validate_ssh_alias("-oProxyCommand=id").is_err());
        assert!(validate_ssh_alias("prod;rm -rf /").is_err());
        assert!(validate_ssh_alias("prod-01").is_ok());
        let empty = validate_ssh_alias("  ").expect_err("blank alias is rejected");
        assert_eq!((empty.code(), empty.class()), ("SSH-005", kernel::ErrorClass::UserFixable), "{empty}");
    }

    #[test]
    fn s06_control_socket_path_stays_short_and_windows_direct_args_omit_mux() {
        let long_alias = "a".repeat(200);
        let sock = control_socket_path_for(Path::new(DEFAULT_SSH_SOCKET_DIR), &long_alias);
        let sock_str = sock.to_string_lossy();
        assert!(
            sock_str.len() < 80,
            "Unix domain socket path must stay well under 104-byte limit, got {} bytes: {sock_str}",
            sock_str.len()
        );
        assert!(sock_str.ends_with(".sock"));

        let dir = tempdir().expect("tempdir");
        let exec = SystemSshExecutor::new("/usr/bin/ssh", 8, dir.path().to_path_buf(), None);

        // Unix mux args include ControlMaster/ControlPath/ControlPersist + StrictHostKeyChecking=yes.
        let mux_args = exec.build_command_args("prod-api", "uptime", true);
        assert!(mux_args.iter().any(|a| a == "ControlMaster=auto"));
        assert!(mux_args.iter().any(|a| a.starts_with("ControlPath=")));
        assert!(mux_args.iter().any(|a| a == "StrictHostKeyChecking=yes"));
        assert!(!mux_args.iter().any(|a| a.contains("accept-new")));

        // Windows direct args omit ControlMaster/ControlPath while preserving BatchMode & StrictHostKeyChecking=yes.
        let direct_args = exec.build_command_args("prod-api", "uptime", false);
        assert!(!direct_args.iter().any(|a| a.contains("ControlMaster")));
        assert!(!direct_args.iter().any(|a| a.contains("ControlPath")));
        assert!(direct_args.iter().any(|a| a == "BatchMode=yes"));
        assert!(direct_args.iter().any(|a| a == "StrictHostKeyChecking=yes"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn s06_unix_control_master_lifecycle_check_state_disconnect_and_drop_cleanup() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().expect("tempdir");
        let sock_dir = dir.path().join("socks");
        let log_file = dir.path().join("fake_ssh.log");
        let fake_ssh = dir.path().join("fake_ssh.sh");

        let script = format!(
            r#"#!/bin/sh
echo "CALL: $*" >> "{log}"
OP=""
SOCK=""
while [ $# -gt 0 ]; do
  case "$1" in
    -O) OP="$2"; shift 2 ;;
    -S) SOCK="$2"; shift 2 ;;
    -o)
      case "$2" in
        ControlPath=*) SOCK="${{2#ControlPath=}}" ;;
      esac
      shift 2 ;;
    -F) shift 2 ;;
    --) shift; break ;;
    *) shift ;;
  esac
done

if [ "$OP" = "check" ]; then
  if [ -n "$SOCK" ] && [ -f "$SOCK" ]; then
    exit 0
  else
    exit 255
  fi
fi

if [ "$OP" = "exit" ]; then
  if [ -n "$SOCK" ] && [ -f "$SOCK" ]; then
    rm -f "$SOCK"
  fi
  exit 0
fi

# Normal command invocation: simulate ControlMaster creating socket
if [ -n "$SOCK" ]; then
  touch "$SOCK"
fi
echo "fake-ssh-out:$2"
exit 0
"#,
            log = log_file.display()
        );
        fs::write(&fake_ssh, script).expect("write fake ssh");
        fs::set_permissions(&fake_ssh, fs::Permissions::from_mode(0o755)).expect("chmod +x");

        let host = sample_host("prod-api");
        let exec = SystemSshExecutor::new(
            fake_ssh.to_string_lossy().into_owned(),
            5,
            sock_dir.clone(),
            None,
        );

        // Before connect -> Disconnected
        assert_eq!(
            exec.check_state(&host).await.expect("initial check_state"),
            SshHostState::Disconnected
        );

        // Connect -> establishes socket -> Connected
        let state = exec.connect(&host).await.expect("connect");
        assert_eq!(state, SshHostState::Connected);
        assert_eq!(
            exec.check_state(&host).await.expect("connected check_state"),
            SshHostState::Connected
        );

        // Run command reuses control path
        let out = exec
            .run_command(&host, "uptime", Duration::from_secs(5), None)
            .await
            .expect("run_command");
        assert_eq!(out.exit_code, 0);
        assert!(out.stdout.contains("fake-ssh-out:uptime"));

        // Disconnect calls ssh -O exit and clears socket -> Disconnected
        exec.disconnect(&host).await.expect("disconnect");
        assert_eq!(
            exec.check_state(&host).await.expect("disconnected check_state"),
            SshHostState::Disconnected
        );

        // Connect again, then Drop executor without calling disconnect -> Drop runs ssh -O exit!
        exec.connect(&host).await.expect("reconnect");
        let expected_sock = control_socket_path_for(&sock_dir, &host.alias);
        assert!(expected_sock.exists());
        drop(exec);
        assert!(
            !expected_sock.exists(),
            "S-06 Pitfall 3: Drop must clean up active ControlMaster sockets via ssh -O exit"
        );
        let log_content = fs::read_to_string(&log_file).expect("read log");
        assert!(log_content.contains("-O exit"), "expected ssh -O exit in log: {log_content}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn s07_scans_fingerprint_without_touching_known_hosts_and_appends_only_when_explicitly_called() {
        use std::os::unix::fs::PermissionsExt;

        use crate::ssh::{
            append_trusted_host_key, is_unknown_host_key_error, scan_host_key_with_binaries,
        };

        assert!(is_unknown_host_key_error("Host key verification failed."));
        assert!(is_unknown_host_key_error("No ED25519 host key is known for 10.0.1.20"));
        assert!(!is_unknown_host_key_error("Permission denied (publickey)."));

        let dir = tempdir().expect("tempdir");
        let fake_keyscan = dir.path().join("fake_keyscan.sh");
        let fake_keygen = dir.path().join("fake_keygen.sh");
        let known_hosts = dir.path().join(".ssh").join("known_hosts");

        fs::write(
            &fake_keyscan,
            "#!/bin/sh\necho '# 10.0.1.20:22 SSH-2.0-OpenSSH_9.6'\necho '10.0.1.20 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFakeKeyMaterial'\n",
        )
        .expect("write fake keyscan");
        fs::write(
            &fake_keygen,
            "#!/bin/sh\ncat > /dev/null\necho '256 SHA256:TestScannedFingerprint98765 10.0.1.20 (ED25519)'\n",
        )
        .expect("write fake keygen");
        fs::set_permissions(&fake_keyscan, fs::Permissions::from_mode(0o755)).expect("chmod");
        fs::set_permissions(&fake_keygen, fs::Permissions::from_mode(0o755)).expect("chmod");

        let scanned = scan_host_key_with_binaries(
            &fake_keyscan.to_string_lossy(),
            &fake_keygen.to_string_lossy(),
            "10.0.1.20",
            22,
            Duration::from_secs(5),
        )
        .await
        .expect("scan host key");

        assert_eq!(scanned.key_type, "ssh-ed25519");
        assert_eq!(scanned.fingerprint, "SHA256:TestScannedFingerprint98765");
        assert!(
            !known_hosts.exists(),
            "S-07: scanning fingerprint MUST NOT modify known_hosts"
        );

        // Only after explicit user approval do we persist to known_hosts with 0600 permissions.
        append_trusted_host_key(&known_hosts, &scanned).expect("append trusted host key");
        append_trusted_host_key(&known_hosts, &scanned).expect("idempotent second append");

        let content = fs::read_to_string(&known_hosts).expect("read known_hosts");
        assert_eq!(content.lines().count(), 1, "append must be idempotent");
        assert!(content.contains("AAAAC3NzaC1lZDI1NTE5AAAAIFakeKeyMaterial"));

        let mode = fs::metadata(&known_hosts)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "known_hosts must enforce 0600 permissions");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn r03_cancelling_running_sleep_ssh_subprocess_returns_under_one_second() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::Instant;

        use kernel::AppError;
        use tokio::sync::watch;

        let dir = tempdir().expect("tempdir");
        let sock_dir = dir.path().join("socks");
        let fake_ssh = dir.path().join("slow_ssh.sh");

        fs::write(&fake_ssh, "#!/bin/sh\nexec sleep 30\n").expect("write slow ssh");
        fs::set_permissions(&fake_ssh, fs::Permissions::from_mode(0o755)).expect("chmod +x");

        let exec = SystemSshExecutor::new(
            fake_ssh.to_string_lossy().into_owned(),
            5,
            sock_dir,
            None,
        );
        let host = sample_host("slow-box");
        let (cancel_tx, cancel_rx) = watch::channel(false);

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            cancel_tx.send(true).expect("trigger cancel");
        });

        let started = Instant::now();
        let err = exec
            .run_command(&host, "sleep 30", Duration::from_secs(30), Some(cancel_rx))
            .await
            .expect_err("cancelled sleep command must return Err(Cancelled)");
        let elapsed = started.elapsed();

        assert!(
            matches!(err, AppError::Cancelled(_)),
            "expected AppError::Cancelled, got: {err:?}"
        );
        let err_text = err.to_string();
        assert!(
            err_text.contains("远端命令可能仍在运行") && err_text.contains("may still be running"),
            "R-13: cancelled SSH command must explicitly warn that the remote command may still be running, got: {err_text}"
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "R-03: cancelling running SSH subprocess took {:?} (must be < 1s)",
            elapsed
        );
    }
}
