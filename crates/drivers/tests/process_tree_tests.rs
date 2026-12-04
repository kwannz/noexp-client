//! 职责：验证 `CuaDriver` 在超时、取消、持久化会话丢弃与大载荷请求下严格清理整个子进程树（`INFRA-06` / `CUA-02`）。
//! 边界与依赖：`crates/drivers` 集成测试，仅在 Unix 下通过真实子进程组与孙进程 PID 探针验证。
//! 核心不变量/约束：超时、取消与丢弃后 0 孤儿孙进程残留；1 MiB JSON-RPC 载荷无死锁。

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use drivers::{CuaDriver, CuaDriverConfig};
use kernel::{ComputerAction, ComputerActionRequest, ComputerDriver, ComputerSnapshotRequest};
use tempfile::tempdir;

fn write_forking_peer(dir: &Path, pid_file: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("cua-driver-forking.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nsleep 60 &\necho $! > '{}'\nwait\n",
            pid_file.display()
        ),
    )
    .expect("write peer");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

fn alive(pid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run kill -0")
        .success()
}

async fn read_pid(pid_file: &Path) -> i32 {
    let started = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(pid_file) {
            if let Ok(pid) = text.trim().parse() {
                return pid;
            }
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "peer never wrote the grandchild pid"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn assert_gone(pid: i32, what: &str) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if !alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let cleanup = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
    panic!("grandchild {pid} survived {what} (cleanup: {cleanup:?})");
}

fn driver_for(script: PathBuf) -> CuaDriver {
    CuaDriver::new(CuaDriverConfig {
        binary_path: Some(script),
        session_id: None,
        timeout_ms: 30_000,
        disable_auto_discovery: true,
    })
}

#[tokio::test]
async fn timed_out_driver_child_leaves_no_grandchild() {
    let dir = tempdir().expect("tempdir");
    let pid_file = dir.path().join("grandchild.pid");
    let driver = driver_for(write_forking_peer(dir.path(), &pid_file));

    let err = driver
        .snapshot(&ComputerSnapshotRequest {
            window_id: Some("10".into()),
            timeout_ms: Some(500),
            ..ComputerSnapshotRequest::default()
        })
        .await
        .expect_err("a peer that never answers initialize must time out");
    assert_eq!(err.code(), "CMP-057", "{err}");

    let pid = read_pid(&pid_file).await;
    assert_gone(pid, "the timeout").await;
}

#[tokio::test]
async fn cancelled_driver_child_leaves_no_grandchild() {
    let dir = tempdir().expect("tempdir");
    let pid_file = dir.path().join("grandchild.pid");
    let driver = Arc::new(driver_for(write_forking_peer(dir.path(), &pid_file)));

    let running = {
        let driver = Arc::clone(&driver);
        tokio::spawn(async move { driver.list_windows(None).await })
    };
    let pid = read_pid(&pid_file).await;
    assert!(
        driver.cancel_active().await.expect("cancel"),
        "a call was active"
    );
    let err = running
        .await
        .expect("join")
        .expect_err("a cancelled call must fail");
    assert!(err.to_string().contains("cancelled"), "{err}");
    assert_gone(pid, "the cancellation").await;
}

#[tokio::test]
async fn dropping_idle_persistent_driver_kills_child_and_grandchild_tree() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().expect("tempdir");
    let pid_file = dir.path().join("idle_grandchild.pid");
    let script = dir.path().join("cua-driver-persistent-fork.mjs");
    fs::write(
        &script,
        format!(
            r#"#!/usr/bin/env node
import {{ spawn }} from "node:child_process";
import fs from "node:fs";
import readline from "node:readline";
const child = spawn("sleep", ["60"], {{ stdio: "ignore" }});
fs.writeFileSync({pid_path:?}, String(child.pid));
const rl = readline.createInterface({{ input: process.stdin }});
for await (const line of rl) {{
  const msg = JSON.parse(line);
  if (msg.method === "initialize") {{
    process.stdout.write(JSON.stringify({{ jsonrpc: "2.0", id: msg.id, result: {{ protocolVersion: "2025-06-18", capabilities: {{}}, serverInfo: {{ name: "cua-driver", version: "0.73.0" }} }} }}) + "\n");
  }} else if (msg.method === "tools/call") {{
    process.stdout.write(JSON.stringify({{ jsonrpc: "2.0", id: msg.id, result: {{ content: [], structuredContent: {{ windows: [] }} }} }}) + "\n");
  }}
}}
"#,
            pid_path = pid_file.to_string_lossy()
        ),
    )
    .expect("write peer");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");

    let grandchild_pid = {
        let driver = driver_for(script);
        let wins = driver.list_windows(None).await.expect("list_windows");
        assert!(wins.is_empty());
        let pid = read_pid(&pid_file).await;
        assert!(alive(pid), "grandchild should be alive while driver lives");
        pid
    };
    assert_gone(grandchild_pid, "dropping CuaDriver").await;
}

#[tokio::test]
async fn large_1mib_type_text_payload_completes_over_persistent_mcp_stdio() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir().expect("tempdir");
    let script = dir.path().join("cua-driver-large.mjs");
    fs::write(
        &script,
        r#"#!/usr/bin/env node
import readline from "node:readline";
const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
for await (const line of rl) {
  const msg = JSON.parse(line);
  if (msg.method === "initialize") {
    process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: "2025-06-18", capabilities: {}, serverInfo: { name: "cua-driver", version: "0.73.0" } } }) + "\n");
  } else if (msg.method === "tools/call") {
    const len = msg.params.arguments.text.length;
    process.stdout.write(JSON.stringify({
      jsonrpc: "2.0",
      id: msg.id,
      result: {
        content: [{ type: "text", text: `typed ${len}` }],
        structuredContent: {
          effect: "confirmed",
          route: "accessibility",
          delivery: { mode: "background", delivered_count: 1 },
          evidence: [{ kind: "value_readback", detail: String(len) }]
        }
      }
    }) + "\n");
  }
}
"#,
    )
    .expect("write peer");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    let driver = driver_for(script);

    let result = driver
        .execute_action(&ComputerActionRequest {
            action: ComputerAction::Type {
                target_ref: "s00000001:2".to_string(),
                text: "x".repeat(1024 * 1024),
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: false,
            timeout_ms: Some(10_000),
        })
        .await
        .expect("1 MiB MCP JSON-RPC type_text");
    assert!(result.ok);
}
