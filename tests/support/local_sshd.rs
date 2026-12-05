//! 职责：为真实 SSH 回归创建隔离的本机 sshd、密钥和显式配置。
//! 边界与依赖：测试专用，生产代码原样连接真实套接字，不访问用户 SSH 配置。
//! 核心不变量：所有探测与清理只针对本 fixture 的监听器、会话和连接。
#![allow(dead_code)] // Each test binary uses its own subset of the fixture.

use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use drivers::{ssh::control_socket_path_for, SystemSshExecutor};
use kernel::SshHostConfig;

pub struct LocalSshd {
    listener: Option<Child>,
    executor: SystemSshExecutor,
    dir: PathBuf,
    port: u16,
}

fn generate_key(path: &Path) {
    let result = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(path)
        .output()
        .expect("start ssh-keygen for loopback test");
    assert!(
        result.status.success(),
        "ssh-keygen: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

impl LocalSshd {
    pub fn start(dir: &Path) -> Self {
        let host_key = dir.join("host_ed25519");
        let client_key = dir.join("client_ed25519");
        generate_key(&host_key);
        generate_key(&client_key);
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
        let mut instance = Self {
            listener: None,
            executor: SystemSshExecutor::new("ssh", 5, dir.join("socks"), Some(client_config)),
            dir: dir.to_path_buf(),
            port,
        };
        instance.start_server();
        instance
    }

    /// Starts `/usr/sbin/sshd` on the fixture's fixed port and waits until it accepts.
    pub fn start_server(&mut self) {
        assert!(self.listener.is_none(), "temporary sshd already running");
        let log = self.dir.join("sshd.log");
        let mut listener = Command::new("/usr/sbin/sshd")
            .args(["-D", "-e", "-f"])
            .arg(self.dir.join("sshd_config"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&log).unwrap())
            .spawn()
            .expect("start a temporary /usr/sbin/sshd on loopback");
        let deadline = Instant::now() + Duration::from_secs(3);
        while TcpStream::connect(("127.0.0.1", self.port)).is_err() {
            assert!(
                listener.try_wait().unwrap().is_none() && Instant::now() < deadline,
                "temporary sshd failed to listen: {}",
                fs::read_to_string(&log).unwrap()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        self.listener = Some(listener);
    }

    /// Stops the listening sshd so new connections are refused. Sessions that are already
    /// open keep their own per-connection sshd process until their client leaves.
    pub fn stop_server(&mut self) {
        if let Some(mut listener) = self.listener.take() {
            listener.kill().expect("stop temporary sshd");
            listener.wait().expect("reap temporary sshd");
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while TcpStream::connect(("127.0.0.1", self.port)).is_ok() {
            assert!(
                Instant::now() < deadline,
                "temporary sshd still accepting after stop"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Replaces the server's host key with a new one and restarts sshd. The client's
    /// `known_hosts` keeps the previous key, so the next connection sees a changed fingerprint.
    pub fn rotate_host_key(&mut self) {
        self.stop_server();
        let host_key = self.dir.join("host_ed25519");
        fs::remove_file(&host_key).unwrap();
        fs::remove_file(host_key.with_extension("pub")).unwrap();
        generate_key(&host_key);
        self.start_server();
    }

    /// Process id of the fixture alias's OpenSSH ControlMaster, read from `ssh -O check`.
    pub fn master_pid(&self) -> Option<u32> {
        master_pid_at(
            &control_socket_path_for(self.executor.socket_dir(), &self.host().alias),
            &self.host().alias,
        )
    }

    /// Kills the ControlMaster with SIGKILL, as a crashed client or dropped link would.
    pub fn kill_master(&self) -> u32 {
        let pid = self.master_pid().expect("a live ControlMaster to kill");
        let status = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success(), "kill -9 {pid}");
        let deadline = Instant::now() + Duration::from_secs(3);
        while self.master_pid().is_some() {
            assert!(
                Instant::now() < deadline,
                "ControlMaster {pid} still answers"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        pid
    }

    pub fn session_pids(&self) -> Vec<u32> {
        let Some(listener) = &self.listener else {
            return Vec::new();
        };
        let output = Command::new("ps")
            .args(["-axo", "pid=,ppid="])
            .output()
            .unwrap();
        assert!(output.status.success());
        let rows: Vec<(u32, u32)> = String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
            })
            .collect();
        let mut owned = std::collections::HashSet::from([listener.id()]);
        loop {
            let before = owned.len();
            for (pid, parent) in &rows {
                if owned.contains(parent) {
                    owned.insert(*pid);
                }
            }
            if before == owned.len() {
                break;
            }
        }
        owned.remove(&listener.id());
        owned.into_iter().collect()
    }

    pub fn known_hosts(&self) -> PathBuf {
        self.dir.join("known_hosts")
    }

    pub fn port(&self) -> u16 {
        self.port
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
            remote_dir: None,
        }
    }
}

/// Reads the actual OpenSSH master PID at an explicitly owned test socket.
pub fn master_pid_at(socket: &Path, alias: &str) -> Option<u32> {
    let output = Command::new("ssh")
        .args(["-F", "/dev/null", "-O", "check", "-S"])
        .arg(socket)
        .arg(alias)
        .stdin(Stdio::null())
        .output()
        .expect("run ssh -O check");
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stderr);
    text.split_once("pid=")?.1.split_once(')')?.0.parse().ok()
}

/// Whether a process id is alive (not exited and not a zombie), read from real `ps`.
pub fn process_running(pid: u32) -> bool {
    let output = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output()
        .expect("run ps");
    let state = String::from_utf8_lossy(&output.stdout);
    !state.trim().is_empty() && !state.trim_start().starts_with('Z')
}

/// A remote `sleep <marker>` that first deletes its own process-group record (as a cleaned
/// remote /tmp would), so noexp cannot find it to stop it.
pub fn unrecorded_sleep(marker: &str) -> String {
    format!(
        "for f in /tmp/noexp-ssh-*.pid; do [ \"$(cat \"$f\")\" = \"$PPID\" ] && rm -f \"$f\"; done; sleep {marker}; echo never"
    )
}

/// Kills every process whose command line contains `marker` (remote processes of a loopback sshd).
pub fn kill_matching(marker: &str) {
    for pid in pids_matching(marker) {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

/// Process ids whose full command line contains `needle`, read from real `ps`.
pub fn pids_matching(needle: &str) -> Vec<u32> {
    let output = Command::new("ps")
        .args(["-axo", "pid=,stat=,command="])
        .output()
        .expect("run ps");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains(needle))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let stat = fields.next()?;
            (!stat.starts_with('Z')).then_some(pid)
        })
        .collect()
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
        let Some(mut listener) = self.listener.take() else {
            return;
        };
        if let Err(error) = listener.kill() {
            if listener.try_wait().ok().flatten().is_none() {
                eprintln!("Could not stop temporary sshd: {error}");
            }
        }
        if let Err(error) = listener.wait() {
            eprintln!("Could not reap temporary sshd: {error}");
        }
    }
}
