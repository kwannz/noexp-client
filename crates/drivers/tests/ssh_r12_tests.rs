//! Card 4.6 (R12) OpenSSH port forwarding & keepalive driver tests.
//!
//! Tests real command construction (`ServerAliveInterval=15`, `ServerAliveCountMax=3`,
//! `ssh -O forward -L ...`, `ssh -O cancel -L ...`), real local port conflict detection &
//! fallback via `TcpListener`, and live local unprivileged `sshd` ControlMaster forwarding
//! when the host environment permits starting a temporary `sshd`.
//! Per U12: NEVER connects to any user SSH host or touches `~/.ssh`.

use std::net::TcpListener;

use drivers::ssh::{pick_local_forward_port, SystemSshExecutor};

#[test]
fn r12_control_master_startup_includes_keepalive_options() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let exec = SystemSshExecutor::new("ssh", 8, tmp.path().to_path_buf(), None);

    let mux_args = exec.build_command_args("devbox", "uptime", true);
    assert!(
        mux_args
            .windows(2)
            .any(|w| w == ["-o", "ServerAliveInterval=15"]),
        "ControlMaster args must include ServerAliveInterval=15, got: {mux_args:?}"
    );
    assert!(
        mux_args
            .windows(2)
            .any(|w| w == ["-o", "ServerAliveCountMax=3"]),
        "ControlMaster args must include ServerAliveCountMax=3, got: {mux_args:?}"
    );
    assert!(
        mux_args
            .windows(2)
            .any(|w| w == ["-o", "ControlMaster=auto"]),
        "ControlMaster args must include ControlMaster=auto, got: {mux_args:?}"
    );
}

#[test]
fn r12_build_forward_and_cancel_args_use_control_socket_and_localhost_target() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cfg = tmp.path().join("ssh_config");
    std::fs::write(&cfg, "Host lab\n  HostName 127.0.0.1\n").expect("write cfg");
    let exec = SystemSshExecutor::new("ssh", 8, tmp.path().to_path_buf(), Some(cfg));

    let fwd = exec.build_forward_args("forward", 8080, 3000, "lab");
    assert_eq!(fwd[0], "-O");
    assert_eq!(fwd[1], "forward");
    assert!(fwd.windows(2).any(|w| w == ["-L", "8080:localhost:3000"]));
    assert!(fwd.windows(2).any(|w| w
        == [
            "-S",
            &fwd[fwd.iter().position(|a| a == "-S").expect("-S") + 1]
        ]));
    assert_eq!(fwd[fwd.len() - 2], "--");
    assert_eq!(fwd[fwd.len() - 1], "lab");

    let cancel = exec.build_forward_args("cancel", 8080, 3000, "lab");
    assert_eq!(cancel[0], "-O");
    assert_eq!(cancel[1], "cancel");
    assert!(cancel
        .windows(2)
        .any(|w| w == ["-L", "8080:localhost:3000"]));
}

#[test]
fn r12_local_port_conflict_picks_available_port_with_explicit_user_notice() {
    // Bind a real TCP listener on 127.0.0.1:0 so its port is genuinely occupied.
    let occupied_listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind occupied port");
    let occupied_port = occupied_listener.local_addr().expect("addr").port();

    let (resolved, notice) =
        pick_local_forward_port(occupied_port).expect("fallback to available port");
    assert_ne!(
        resolved, occupied_port,
        "occupied local port must be replaced with an available port"
    );
    assert!(resolved > 0);
    let notice_text = notice.expect("must explicitly inform user when requested port was occupied");
    assert!(
        notice_text.contains(&occupied_port.to_string())
            && notice_text.contains(&resolved.to_string()),
        "notice must mention both requested and fallback port, got: {notice_text}"
    );

    // Freeing the listener makes the port selectable with no fallback notice.
    drop(occupied_listener);
    let (free_port, free_notice) = pick_local_forward_port(occupied_port).expect("bind freed port");
    assert_eq!(free_port, occupied_port);
    assert!(
        free_notice.is_none(),
        "free port should not emit conflict notice"
    );
}

#[cfg(unix)]
#[path = "../../../tests/support/local_sshd.rs"]
mod local_sshd;

#[cfg(unix)]
#[test]
fn r12_live_local_sshd_control_master_port_forward_and_cancel() {
    use kernel::{SshDriver, SshHostState};
    use std::io::{Read, Write};
    use std::time::Duration;

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let tmp = tempfile::tempdir().unwrap();
        let server = local_sshd::LocalSshd::start(tmp.path());
        let exec = server.executor();
        let host = server.host();
        // 2. Start a real "remote" TCP service on localhost:<remote_port>
        let remote_listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind remote svc");
        let remote_port = remote_listener.local_addr().expect("remote addr").port();
        let service = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = remote_listener.accept() {
                let _ = stream.write_all(b"NOEXP_R12_TUNNEL_OK\n");
            }
        });

        let state = exec.connect(&host).await.expect("connect to local sshd");
        assert_eq!(state, SshHostState::Connected);
        assert_eq!(
            exec.check_state(&host).await.expect("check_state"),
            SshHostState::Connected
        );

        // 4. Test port conflict fallback + REAL OpenSSH `-O forward -L` tunnel!
        let occupied = TcpListener::bind(("127.0.0.1", 0)).expect("occupy local port");
        let occupied_port = occupied.local_addr().expect("addr").port();
        let fwd = exec
            .forward_port(&host, occupied_port, remote_port)
            .await
            .expect("ssh -O forward must succeed via ControlMaster");
        assert_ne!(fwd.local_port, occupied_port);
        assert!(
            fwd.notice.is_some(),
            "must emit explicit port-conflict notice"
        );

        // Connect to forwarded local port and verify real bytes traversed the OpenSSH tunnel!
        let mut tunnel_stream = std::net::TcpStream::connect(("127.0.0.1", fwd.local_port))
            .expect("connect through ssh forwarded local port");
        tunnel_stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set timeout");
        let mut buf = String::new();
        tunnel_stream.read_to_string(&mut buf).expect("read tunnel");
        assert_eq!(buf.trim(), "NOEXP_R12_TUNNEL_OK");

        service.join().expect("loopback tunnel service");

        // 5. Cancel forward via `ssh -O cancel` and disconnect cleanly.
        let cancelled = exec
            .cancel_forward(&host, fwd.local_port, remote_port)
            .await
            .expect("ssh -O cancel");
        assert!(cancelled, "ssh -O cancel must succeed");
        drop(occupied);
        exec.disconnect(&host).await.expect("disconnect");
        assert_eq!(
            exec.check_state(&host)
                .await
                .expect("check_state after disconnect"),
            SshHostState::Disconnected
        );
    });
}
