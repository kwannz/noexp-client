//! 职责：以真实 PTY 子进程验证输入、尺寸、取消、后台保留与进程清理。
//! 边界与依赖：只在临时目录运行 shell，不读取用户配置或访问外部服务。
//! 核心不变量：执行结束或所有权释放后，未明确保留的进程及其子进程都被回收。

#![cfg(unix)]

use drivers::terminal::ManagedTerminal;
use kernel::{TerminalExecRequest, TerminalSandboxPolicy, TerminalSize};

use std::sync::{Arc, Mutex};
use std::time::Duration;

fn request(cwd: &str, id: &str, command: &str) -> TerminalExecRequest {
    TerminalExecRequest {
        exec_id: Some(id.into()),
        conversation_id: None,
        cwd: Some(cwd.into()),
        command: command.into(),
        timeout_secs: Some(20),
    }
}

#[tokio::test]
async fn pty_accepts_input_resizes_and_cleans_up_on_exit() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let req = request(
        dir.path().to_str().unwrap(),
        "interactive",
        "read value; stty size; printf 'value=%s\\n' \"$value\"",
    );
    let output = Arc::new(Mutex::new(String::new()));
    let chunks = output.clone();
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
    let worker = terminal.clone();
    let run = tokio::spawn(async move {
        worker
            .exec_pty(
                &req,
                &policy,
                TerminalSize { rows: 24, cols: 80 },
                Some(Arc::new(move |_, text| {
                    chunks.lock().unwrap().push_str(text)
                })),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while terminal.pty_sessions().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    terminal
        .resize_pty(
            "interactive",
            TerminalSize {
                rows: 37,
                cols: 101,
            },
        )
        .unwrap();
    terminal.write_pty("interactive", "hello\n").await.unwrap();
    let result = run.await.unwrap().unwrap();
    assert_eq!(result.exit_code, 0);
    assert!(result.stdout.contains("37 101"), "{}", result.stdout);
    assert!(result.stdout.contains("value=hello"));
    assert!(output.lock().unwrap().contains("value=hello"));
    assert!(terminal.pty_sessions().is_empty());
}

async fn wait_for_session(terminal: &ManagedTerminal) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while terminal.pty_sessions().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

fn run_sleep(
    terminal: &ManagedTerminal,
    dir: &std::path::Path,
    id: &str,
) -> tokio::task::JoinHandle<kernel::AppResult<kernel::TerminalExecResult>> {
    let worker = terminal.clone();
    let req = request(
        dir.to_str().unwrap(),
        id,
        "sleep 60 & echo $! > child.pid; wait",
    );
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.into()), None, false);
    tokio::spawn(async move {
        worker
            .exec_pty(&req, &policy, TerminalSize { rows: 24, cols: 80 }, None)
            .await
    })
}

#[tokio::test]
async fn dropping_an_attached_execution_kills_its_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let run = run_sleep(&terminal, dir.path(), "attached");
    wait_for_session(&terminal).await;
    let pid = read_child_pid(dir.path()).await;
    run.abort();
    assert!(run.await.unwrap_err().is_cancelled());
    assert!(terminal.pty_sessions().is_empty());
    assert_process_ended(pid).await;
}

#[cfg(unix)]
async fn assert_process_ended(pid: i32) {
    let pid = rustix::process::Pid::from_raw(pid).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while rustix::process::test_kill_process(pid).is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("child process must be reaped");
}

#[tokio::test]
async fn detached_session_survives_caller_drop_but_shutdown_kills_it() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let run = run_sleep(&terminal, dir.path(), "detached");
    wait_for_session(&terminal).await;
    let pid = read_child_pid(dir.path()).await;
    assert!(terminal.detach_pty("detached").unwrap().detached);
    run.abort();
    assert!(run.await.unwrap_err().is_cancelled());
    assert_eq!(terminal.pty_sessions().len(), 1);
    terminal.shutdown_pty();
    assert!(terminal.pty_sessions().is_empty());
    assert_process_ended(pid).await;
}

#[tokio::test]
async fn empty_invalid_failure_and_cancel_states_are_real() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
    let size = TerminalSize { rows: 24, cols: 80 };
    for command in ["", "  "] {
        assert!(terminal
            .exec_pty(
                &request(dir.path().to_str().unwrap(), "invalid", command),
                &policy,
                size,
                None
            )
            .await
            .is_err());
    }
    assert!(terminal
        .exec_pty(
            &request(dir.path().to_str().unwrap(), "invalid", "true"),
            &policy,
            TerminalSize { rows: 0, cols: 80 },
            None
        )
        .await
        .is_err());
    let failed = terminal
        .exec_pty(
            &request(dir.path().to_str().unwrap(), "failed", "exit 7"),
            &policy,
            size,
            None,
        )
        .await
        .unwrap();
    assert_eq!(failed.exit_code, 7);
    assert!(failed.stdout.is_empty());
    let run = run_sleep(&terminal, dir.path(), "cancel");
    wait_for_session(&terminal).await;
    assert!(terminal.cancel("cancel"));
    assert_ne!(run.await.unwrap().unwrap().exit_code, 0);
    assert!(terminal.pty_sessions().is_empty());
    assert!(terminal.write_pty("cancel", "echo after\n").await.is_err());
    assert!(terminal.resize_pty("missing", size).is_err());
}

async fn read_child_pid(dir: &std::path::Path) -> i32 {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(text) = std::fs::read_to_string(dir.join("child.pid")) {
                if let Ok(pid) = text.trim().parse() {
                    return pid;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn killing_interactive_shell_also_ends_its_background_job_group() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let req = request(dir.path().to_str().unwrap(), "jobs", "exec /bin/sh -i");
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
    let worker = terminal.clone();
    let run = tokio::spawn(async move {
        worker
            .exec_pty(&req, &policy, TerminalSize { rows: 24, cols: 80 }, None)
            .await
    });
    wait_for_session(&terminal).await;
    terminal
        .write_pty("jobs", "sleep 60 & echo $! > child.pid\n")
        .await
        .unwrap();
    let pid = read_child_pid(dir.path()).await;
    terminal
        .signal_pty("jobs", kernel::TerminalSignal::Kill)
        .unwrap();
    let ended = tokio::time::timeout(Duration::from_millis(750), run).await;
    let child = rustix::process::Pid::from_raw(pid).unwrap();
    let alive = tokio::time::timeout(Duration::from_millis(500), async {
        while rustix::process::test_kill_process(child).is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .is_err();
    if alive {
        rustix::process::kill_process(child, rustix::process::Signal::KILL).unwrap();
    }
    assert!(
        !alive,
        "background job must not survive terminal termination"
    );
    assert!(ended.is_ok(), "PTY output must close with every job group");
}

#[tokio::test]
async fn pty_stream_preserves_utf8_split_across_os_reads() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
    let output = Arc::new(Mutex::new(String::new()));
    let chunks = output.clone();
    let result = terminal
        .exec_pty(
            &request(
                dir.path().to_str().unwrap(),
                "utf8",
                "printf '\\344'; sleep 0.03; printf '\\270\\255'",
            ),
            &policy,
            TerminalSize { rows: 24, cols: 80 },
            Some(Arc::new(move |_, chunk| {
                chunks.lock().unwrap().push_str(chunk)
            })),
        )
        .await
        .unwrap();
    assert_eq!(result.stdout, "中");
    assert_eq!(*output.lock().unwrap(), "中");
}

#[tokio::test]
async fn stop_delivers_term_and_drains_the_shells_final_output() {
    let dir = tempfile::tempdir().unwrap();
    let terminal = ManagedTerminal::new();
    let req = request(
        dir.path().to_str().unwrap(),
        "term-signal",
        "trap 'printf stopped; exit 0' TERM; printf ready; read value",
    );
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
    let output = Arc::new(Mutex::new(String::new()));
    let captured = output.clone();
    let worker = terminal.clone();
    let run = tokio::spawn(async move {
        worker
            .exec_pty(
                &req,
                &policy,
                TerminalSize { rows: 24, cols: 80 },
                Some(Arc::new(move |_, text| {
                    captured.lock().unwrap().push_str(text)
                })),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while !output.lock().unwrap().contains("ready") {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    terminal
        .signal_pty("term-signal", kernel::TerminalSignal::Stop)
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(result.exit_code, 0);
    assert!(result.stdout.contains("stopped"));
    assert!(output.lock().unwrap().contains("stopped"));
    assert!(terminal.pty_sessions().is_empty());
}

#[test]
fn pe10_arbitrary_utf8_chunks_survive_real_pty_reads() {
    use proptest::prelude::*;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let strategy = (
        prop::collection::vec(
            prop::sample::select(vec!['中', '文', '😀', 'e', '\u{301}', '\u{200d}']),
            1..10,
        ),
        1usize..7,
    );
    proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        ..Default::default()
    })
    .run(&strategy, |(chars, size)| {
        runtime.block_on(async {
            let text: String = chars.into_iter().collect();
            let command = text
                .as_bytes()
                .chunks(size)
                .map(|chunk| {
                    let escaped = chunk
                        .iter()
                        .map(|byte| format!("\\{byte:03o}"))
                        .collect::<String>();
                    format!("printf '{escaped}'; sleep 0.002")
                })
                .collect::<Vec<_>>()
                .join("; ");
            let dir = tempfile::tempdir().unwrap();
            let terminal = ManagedTerminal::new();
            let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
            let shown = Arc::new(Mutex::new(String::new()));
            let captured = shown.clone();
            let output = terminal
                .exec_pty(
                    &request(dir.path().to_str().unwrap(), "pe10-utf8", &command),
                    &policy,
                    TerminalSize { rows: 24, cols: 80 },
                    Some(Arc::new(move |_, text| {
                        captured.lock().unwrap().push_str(text)
                    })),
                )
                .await
                .unwrap();
            assert_eq!(output.stdout, text);
            assert_eq!(*shown.lock().unwrap(), text);
        });
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn pe10_large_unicode_output_survives_multiple_real_pty_reads() {
    let dir = tempfile::tempdir().unwrap();
    let text = "中👩‍💻é".repeat(2048);
    std::fs::write(dir.path().join("unicode.txt"), &text).unwrap();
    let terminal = ManagedTerminal::new();
    let policy = TerminalSandboxPolicy::for_workspace(Some(dir.path().into()), None, false);
    let chunks = Arc::new(Mutex::new(Vec::<String>::new()));
    let captured = chunks.clone();
    let result = terminal
        .exec_pty(
            &request(
                dir.path().to_str().unwrap(),
                "large-utf8",
                "cat unicode.txt",
            ),
            &policy,
            TerminalSize { rows: 24, cols: 80 },
            Some(Arc::new(move |_, chunk| {
                captured.lock().unwrap().push(chunk.to_string())
            })),
        )
        .await
        .unwrap();
    assert_eq!(result.stdout, text);
    let chunks = chunks.lock().unwrap();
    assert!(
        chunks.len() > 1,
        "the payload must traverse multiple actual PTY reads"
    );
    assert_eq!(chunks.concat(), text);
}
