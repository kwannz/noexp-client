//! 职责：CROSS-PLATFORM-PACKAGE-01 在真实 Linux bubblewrap 内验证文件隔离与 Unix socket。
//! 边界与依赖：临时目录、真实 bwrap/python3 与真实 UDS；通过 drivers 的唯一进程入口执行。
//! 核心不变量：Plan 不可写工作区、不可读取密钥或 SSH 目录；UDS 可跨隔离网络传递数据。

use super::*;
use crate::process::RunLimits;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::time::{Duration, Instant};

#[tokio::test]
async fn real_bwrap_blocks_secrets_and_plan_writes_while_uds_remains_connected() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let workspace = root.path().join("workspace");
    let data = root.path().join("data");
    let scratch = root.path().join("scratch");
    let ssh = home.join(".ssh");
    for dir in [&home, &workspace, &data, &scratch, &ssh] {
        fs::create_dir_all(dir).unwrap();
    }
    let secret = workspace.join(".noexp_secret");
    let ssh_key = ssh.join("id_ed25519");
    fs::write(&secret, "local-test-only").unwrap();
    fs::write(&ssh_key, "local-test-only").unwrap();
    let socket = root.path().join("proxy.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let peer = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut bytes = [0; 4];
                    stream.read_exact(&mut bytes).unwrap();
                    assert_eq!(&bytes, b"ping");
                    stream.write_all(b"pong").unwrap();
                    return;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("UDS request failed: {e}"),
            }
        }
    });
    let policy = PiSandboxPolicy {
        workspace_root: Some(workspace.clone()),
        data_dir: Some(data),
        read_only_workspace: true,
        proxy_uds_path: Some(socket.clone()),
        loopback_proxy_port: Some(41234),
        ..PiSandboxPolicy::default()
    };
    let program = r#"
import pathlib, socket, sys
for name in sys.argv[1:3]:
    try:
        assert pathlib.Path(name).read_text() != 'local-test-only'
    except OSError:
        pass
try:
    pathlib.Path(sys.argv[3]).write_text('forbidden')
except OSError:
    pass
else:
    raise AssertionError('Plan wrote the workspace')
with socket.socket(socket.AF_UNIX) as connection:
    connection.settimeout(5)
    connection.connect(sys.argv[4])
    connection.sendall(b'ping')
    assert connection.recv(4) == b'pong'
print('bwrap and UDS passed')
"#;
    let args = build_pi_linux_bwrap_args(
        &policy,
        &scratch,
        &home,
        Path::new("/usr/bin/python3"),
        &[
            "-c".into(),
            program.into(),
            secret.to_string_lossy().into_owned(),
            ssh_key.to_string_lossy().into_owned(),
            workspace.join("new-file").to_string_lossy().into_owned(),
            socket.to_string_lossy().into_owned(),
        ],
    )
    .unwrap();
    let result = process::output(
        ProcessSpec::new(LINUX_BWRAP_BIN).args(args),
        RunLimits::new(Some(Duration::from_secs(25))),
    )
    .await
    .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    peer.join().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        "bwrap and UDS passed"
    );
    assert_eq!(fs::read_to_string(secret).unwrap(), "local-test-only");
    assert!(!workspace.join("new-file").exists());
}
