#[cfg(test)]
mod s06_tests {
    use std::fs;
    use std::path::Path;

    use tempfile::tempdir;

    use crate::ssh::{
        control_socket_path_for, parse_ssh_config_file, validate_ssh_alias, SystemSshExecutor,
        DEFAULT_SSH_SOCKET_DIR,
    };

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
        assert_eq!(
            (empty.code(), empty.class()),
            ("SSH-005", kernel::ErrorClass::UserFixable),
            "{empty}"
        );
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

    #[test]
    fn s07_classifies_unknown_host_key_errors() {
        use crate::ssh::is_unknown_host_key_error;

        assert!(is_unknown_host_key_error("Host key verification failed."));
        assert!(is_unknown_host_key_error(
            "No ED25519 host key is known for 10.0.1.20"
        ));
        assert!(!is_unknown_host_key_error("Permission denied (publickey)."));
    }
}
