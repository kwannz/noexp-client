//! 职责：共享 CLI 集成测试的真实应用、环回模型网关和双工输入输出。
//! 边界与依赖：只替代外部模型网关，SQLite、Git 与 pi 均执行真实代码。
//! 核心不变量：每个客户端使用独立临时目录；退出必须回收实际 pi 进程。
#![allow(dead_code)]
#[path = "../../../../tests/support/application.rs"]
pub mod application;
#[path = "../../../../tests/support/responses.rs"]
mod responses;
use app::AppContext;
use serde_json::{json, Value};
use server::cli::{protocol::PromptOptions, serve_rpc};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
#[derive(Clone)]
pub enum Step {
    Text(&'static str),
    Write,
    Ssh { profile: String, command: String },
    Refuse,
    Hold,
    LargeHold,
    Burst,
    SteerGate(Arc<tokio::sync::Notify>),
}

pub struct Gateway {
    pub addr: std::net::SocketAddr,
    pub seen: Arc<Mutex<Vec<Value>>>,
    task: JoinHandle<()>,
}
impl Gateway {
    pub async fn start(steps: Vec<Step>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&seen);
        let task = tokio::spawn(async move {
            let mut steps: VecDeque<_> = steps.into();
            loop {
                let (mut socket, request) = responses::accept(&listener).await;
                if request.body["instructions"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("[TASK:"))
                {
                    responses::reply(
                        socket,
                        "200 OK",
                        "text/event-stream",
                        &responses::streamed(
                            "title",
                            "",
                            &["{\"title\":\"CLI\",\"needsRefinement\":false}"],
                            None,
                        ),
                    )
                    .await;
                    continue;
                }
                recorded.lock().unwrap().push(request.body);
                match steps.pop_front().expect("unexpected gateway request") {
                    Step::Text(text) => {
                        responses::reply(
                            socket,
                            "200 OK",
                            "text/event-stream",
                            &responses::streamed("reply", "", &[text], None),
                        )
                        .await
                    }
                    Step::Burst => {
                        let chunks = vec!["burst"; 2000];
                        responses::reply(
                            socket,
                            "200 OK",
                            "text/event-stream",
                            &responses::streamed("burst", "", &chunks, None),
                        )
                        .await;
                    }
                    Step::Refuse => {
                        responses::reply(socket, "401 Unauthorized", "application/json", "{\"error\":{\"message\":\"Authorization rejected\",\"code\":\"invalid_api_key\"}}").await;
                    }
                    Step::Write => {
                        let output = json!([{"type":"function_call","id":"fc_write","call_id":"call_write","name":"write","arguments":json!({"path":"approved.txt","content":"approved"}).to_string(),"status":"completed"}]);
                        responses::reply(
                            socket,
                            "200 OK",
                            "text/event-stream",
                            &responses::completed("tool", output),
                        )
                        .await;
                    }
                    Step::Ssh { profile, command } => {
                        let output = json!([{"type":"function_call","id":"fc_ssh","call_id":"call_ssh","name":"ssh_exec","arguments":json!({"profile_id":profile,"command":command}).to_string(),"status":"completed"}]);
                        responses::reply(
                            socket,
                            "200 OK",
                            "text/event-stream",
                            &responses::completed("ssh-tool", output),
                        )
                        .await;
                    }
                    Step::SteerGate(release) => {
                        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").await.unwrap();
                        socket.write_all(b"data: {\"type\":\"response.output_text.delta\",\"item_id\":\"msg\",\"output_index\":0,\"content_index\":0,\"delta\":\"started\"}\n\n").await.unwrap();
                        release.notified().await;
                        socket.write_all(responses::completed("initial", json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"started"}]}])).as_bytes()).await.unwrap();
                    }
                    hold @ (Step::Hold | Step::LargeHold) => {
                        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").await.unwrap();
                        let delta = if matches!(hold, Step::LargeHold) {
                            "x".repeat(131072)
                        } else {
                            "started".into()
                        };
                        let event = json!({"type":"response.output_text.delta","item_id":"msg","output_index":0,"content_index":0,"delta":delta});
                        socket
                            .write_all(format!("data: {event}\n\n").as_bytes())
                            .await
                            .unwrap();
                        let mut bytes = [0; 1];
                        use tokio::io::AsyncReadExt;
                        let _closed = socket.read(&mut bytes).await;
                    }
                }
            }
        });
        Self { addr, seen, task }
    }
}
impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn isolated_context(gateway: &Gateway) -> (TempDir, AppContext, PathBuf) {
    // OpenSSH appends a random suffix to ControlPath; keep the test socket below sun_path.
    let dir = if cfg!(unix) {
        tempfile::tempdir_in("/tmp")
    } else {
        tempfile::tempdir()
    }
    .unwrap();
    let workspace = dir.path().join("project");
    std::fs::create_dir(&workspace).unwrap();
    for args in [
        vec!["init", "--quiet"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@localhost",
            "commit",
            "--allow-empty",
            "--quiet",
            "-m",
            "Initial",
        ],
    ] {
        assert!(Command::new("git")
            .current_dir(&workspace)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let ctx = application::context(
        &dir.path().join("data"),
        gateway.addr,
        "sk-cli-test-only-not-a-real-key",
    );
    (dir, ctx, workspace)
}

pub struct Client {
    pub input: WriteHalf<DuplexStream>,
    pub output: Lines<BufReader<ReadHalf<DuplexStream>>>,
    pub run: JoinHandle<kernel::AppResult<u8>>,
    pub ctx: AppContext,
    pub dir: TempDir,
}
impl Client {
    pub fn start(gateway: &Gateway) -> Self {
        Self::bounded(gateway, 262144)
    }
    pub fn bounded(gateway: &Gateway, capacity: usize) -> Self {
        let (dir, ctx, workspace) = isolated_context(gateway);
        let (client, server) = tokio::io::duplex(capacity);
        let (server_read, server_write) = tokio::io::split(server);
        let (read, input) = tokio::io::split(client);
        let run = tokio::spawn(serve_rpc(
            ctx.clone(),
            BufReader::new(server_read),
            server_write,
            PromptOptions {
                cwd: Some(workspace.to_string_lossy().into_owned()),
                mode: Some(kernel::PermissionMode::Collaborate),
                ..PromptOptions::default()
            },
        ));
        Self {
            input,
            output: BufReader::new(read).lines(),
            run,
            ctx,
            dir,
        }
    }
    pub async fn send(&mut self, frame: Value) {
        self.input
            .write_all(format!("{frame}\n").as_bytes())
            .await
            .unwrap();
    }
    pub async fn next(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(25), self.output.next_line())
            .await
            .expect("RPC event timeout")
            .unwrap()
            .expect("RPC event stream ended");
        serde_json::from_str(&line).expect("JSONL only")
    }
    pub async fn until(&mut self, predicate: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut frames = Vec::new();
        loop {
            let frame = self.next().await;
            let done = predicate(&frame);
            frames.push(frame);
            if done {
                return frames;
            }
        }
    }
    pub async fn finish(mut self, expected: u8) {
        self.input.shutdown().await.unwrap();
        while self.output.next_line().await.unwrap().is_some() {}
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(15), self.run)
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            expected
        );
        let telemetry = self.ctx.pi.pool_telemetry();
        assert_eq!(telemetry.active_leases, 0);
        assert_eq!(telemetry.live_processes, 0);
    }
}
