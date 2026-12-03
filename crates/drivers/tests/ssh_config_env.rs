//! DBG-04: the OpenSSH client config can be named by a variable, so tests and the bench list
//! aliases from a temporary ssh_config instead of the user's `~/.ssh/config`.
//! Its own test binary: it changes this process's environment.

use drivers::ssh::SystemSshExecutor;
use kernel::env::SSH_CONFIG;
use kernel::ports::SshDriver;
use kernel::SshConfigAlias;

#[test]
fn the_default_ssh_client_reads_the_config_the_variable_names() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = tmp.path().join("ssh_config");
    std::fs::write(
        &cfg,
        "Host dbg04-probe\n  HostName 127.0.0.1\n  User tester\n  Port 2222\nHost *\n  ServerAliveInterval 5\n",
    )
    .expect("write ssh_config");
    std::env::set_var(SSH_CONFIG.name, &cfg);

    let exec = SystemSshExecutor::default();
    let aliases = exec.list_config_aliases().expect("list aliases");
    assert_eq!(
        aliases,
        vec![SshConfigAlias {
            alias: "dbg04-probe".into(),
            host_name: Some("127.0.0.1".into()),
            user: Some("tester".into()),
            port: Some(2222),
        }],
        "the aliases must come from the file the variable names"
    );
    let args = exec.build_command_args("dbg04-probe", "true", false);
    assert!(
        args.windows(2)
            .any(|w| w[0] == "-F" && w[1] == cfg.to_string_lossy()),
        "ssh must be started with the same config file, got {args:?}"
    );

    // Empty means unset: back to the user's own config path.
    std::env::set_var(SSH_CONFIG.name, "");
    assert_eq!(
        drivers::ssh::default_ssh_config_path(),
        kernel::home_dir().map(|home| home.join(".ssh").join("config"))
    );
    std::env::remove_var(SSH_CONFIG.name);
}
