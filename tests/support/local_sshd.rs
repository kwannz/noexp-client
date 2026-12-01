use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use drivers::{ssh::control_socket_path_for, SystemSshExecutor};
use kernel::SshHostConfig;

pub struct LocalSshd {
    listener: Child,
    executor: SystemSshExecutor,
}

impl LocalSshd {
    pub fn start(dir: &Path) -> Self {
        let host_key = dir.join("host_ed25519");
        let client_key = dir.join("client_ed25519");
        for key in [&host_key, &client_key] {
            let result = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(key)
                .output()
                .expect("start ssh-keygen for loopback test");
            assert!(
                result.status.success(),
                "ssh-keygen: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        let authorized = dir.join("authorized_keys");
        fs::copy(client_key.with_extension("pub"), &authorized).unwrap();
        let port = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let known_hosts = dir.join("known_hosts");
        let public_key = fs::read_to_string(host_key.with_extension("pub")).unwrap();
        fs::write(
            &known_hosts,
            format!("[127.0.0.1]:{port} {}\n", public_key.trim()),
        )
        .unwrap();
        let server_config = dir.join("sshd_config");
        fs::write(
            &server_config,
            format!(
                "ListenAddress 127.0.0.1\nPort {port}\nHostKey \"{}\"\nPidFile \"{}\"\n\
             AuthorizedKeysFile \"{}\"\nUsePAM no\nPasswordAuthentication no\n\
             KbdInteractiveAuthentication no\nPubkeyAuthentication yes\nStrictModes no\n\
             PermitUserRC no\nAllowAgentForwarding no\nAllowTcpForwarding local\n",
                host_key.display(),
                dir.join("sshd.pid").display(),
                authorized.display(),
            ),
        )
        .unwrap();
        let user = Command::new("id")
            .arg("-un")
            .output()
            .expect("current loopback user");
        assert!(user.status.success());
        let user = String::from_utf8(user.stdout).unwrap();
        let client_config = dir.join("ssh_config");
        fs::write(&client_config, format!(
            "Host noexp-loopback\n  HostName 127.0.0.1\n  Port {port}\n  User {}\n\
             IdentityFile \"{}\"\n  UserKnownHostsFile \"{}\"\n  GlobalKnownHostsFile /dev/null\n\
             IdentitiesOnly yes\n  IdentityAgent none\n  UpdateHostKeys no\n  StrictHostKeyChecking yes\n",
            user.trim(), client_key.display(), known_hosts.display(),
        )).unwrap();
        let log = dir.join("sshd.log");
        let listener = Command::new("/usr/sbin/sshd")
            .args(["-D", "-e", "-f"])
            .arg(server_config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&log).unwrap())
            .spawn()
            .expect("start a temporary /usr/sbin/sshd on loopback");
        let mut instance = Self {
            listener,
            executor: SystemSshExecutor::new("ssh", 5, dir.join("socks"), Some(client_config)),
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                instance.listener.try_wait().unwrap().is_none() && Instant::now() < deadline,
                "temporary sshd failed to listen: {}",
                fs::read_to_string(&log).unwrap()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        instance
    }

    pub fn executor(&self) -> SystemSshExecutor {
        self.executor.clone()
    }

    pub fn host(&self) -> SshHostConfig {
        SshHostConfig {
            id: "noexp-loopback".into(),
            alias: "noexp-loopback".into(),
            label: "Local OpenSSH".into(),
            read_only_mode: true,
            updated_at: String::new(),
        }
    }
}

impl Drop for LocalSshd {
    fn drop(&mut self) {
        let host = self.host();
        let socket = control_socket_path_for(self.executor.socket_dir(), &host.alias);
        if socket.exists() {
            // Driver clones may still exist in a cancelled Tokio task. Close the test-owned
            // master while both its socket and this fixture's explicit SSH config still exist.
            let result = Command::new("ssh")
                .args(self.executor.build_control_args("exit", &host.alias))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !result.is_ok_and(|status| status.success()) && socket.exists() {
                eprintln!(
                    "Loopback fixture could not close its SSH master at {}",
                    socket.display()
                );
            }
        }
        if let Err(error) = self.listener.kill() {
            if self.listener.try_wait().ok().flatten().is_none() {
                eprintln!("Could not stop temporary sshd: {error}");
            }
        }
        if let Err(error) = self.listener.wait() {
            eprintln!("Could not reap temporary sshd: {error}");
        }
    }
}
