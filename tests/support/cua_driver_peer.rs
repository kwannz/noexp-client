//! 职责：提供面向 Rust 集成测试的真实子进程 `cua-driver mcp`（MCP `2025-06-18` JSON-RPC 2.0）协议对端。
//! 边界与依赖：仅在测试与 `#[cfg(test)]` 中通过 `#[path = "..."]` 引入，经真实 stdio 管道与 `CuaDriver` 通信。
//! 核心不变量/约束：强制校验 `initialize` -> `notifications/initialized` 握手顺序，签发真实 `s<hex8>:<idx>` 令牌、`observations` 与封闭 `ActionResult`。

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use drivers::{CuaDriver, CuaDriverConfig};
use serde_json::{json, Value};

const PEER_SCRIPT: &str = r#"#!/usr/bin/env node
import fs from "node:fs";
import readline from "node:readline";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const STATE_FILE = fileURLToPath(new URL("./state.json", import.meta.url));
const CALLS_LOG = fileURLToPath(new URL("./calls.jsonl", import.meta.url));
const SPAWNS_LOG = fileURLToPath(new URL("./spawns.jsonl", import.meta.url));

const rawArgs = process.argv.slice(2);
fs.appendFileSync(
  SPAWNS_LOG,
  JSON.stringify({ argv: rawArgs, home: process.env.CUA_DRIVER_RS_HOME ?? null, pid: process.pid }) + "\n",
);

if (rawArgs[0] !== "mcp") {
  process.stderr.write(`Expected 'mcp' subcommand, got ${JSON.stringify(rawArgs)}\n`);
  process.exit(2);
}

const loadState = () => JSON.parse(fs.readFileSync(STATE_FILE, "utf8"));
const saveState = (st) => fs.writeFileSync(STATE_FILE, JSON.stringify(st));

const CRC = new Int32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c;
});
const crc32 = (buf) => {
  let c = -1;
  for (const b of buf) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ -1) >>> 0;
};
const pngChunk = (type, data) => {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
};
const makePng = (width, height, shade) => {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  const row = Buffer.alloc(1 + width * 3);
  for (let x = 0; x < width; x++) row.set([shade, 255 - shade, (x * 7) & 0xff], 1 + x * 3);
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", zlib.deflateSync(raw)),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
};

const send = (obj) => {
  process.stdout.write(JSON.stringify(obj) + "\n");
};

const mcpOk = (id, structuredContent, extra = {}) =>
  send({
    jsonrpc: "2.0",
    id,
    result: {
      content: extra.content ?? [{ type: "text", text: "ok" }],
      structuredContent,
      ...(extra.isError !== undefined ? { isError: extra.isError } : {}),
    },
  });

const mcpRefused = (id, code, message) =>
  send({
    jsonrpc: "2.0",
    id,
    result: {
      isError: true,
      content: [{ type: "text", text: message }],
      structuredContent: {
        status: "refused",
        refusal: { code, message },
      },
    },
  });

const widStr = (w) => String(w.window_id ?? w.id);
const widNum = (w) => {
  const raw = String(w.window_id ?? w.id);
  return Number(raw.startsWith("w-") ? raw.slice(2) : raw);
};
const sameApp = (w, app) =>
  w.app_name.toLowerCase().includes(app.toLowerCase()) || w.bundle_id === app;

let initialized = false;
let clientReady = false;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });

for await (const line of rl) {
  if (!line.trim()) continue;
  const msg = JSON.parse(line);
  const st = loadState();

  if (st.crashAlways) {
    process.stderr.write("simulated permanent cua-driver crash\n");
    process.exit(1);
  }
  if (st.crashNextOnce) {
    st.crashNextOnce = false;
    saveState(st);
    process.stderr.write("simulated transient cua-driver crash\n");
    process.exit(1);
  }

  if (msg.method === "initialize") {
    if (msg.params?.protocolVersion !== "2025-06-18") {
      send({ jsonrpc: "2.0", id: msg.id, error: { code: -32602, message: "unsupported protocolVersion" } });
      continue;
    }
    initialized = true;
    send({
      jsonrpc: "2.0",
      id: msg.id,
      result: {
        protocolVersion: "2025-06-18",
        capabilities: { tools: {} },
        serverInfo: { name: "cua-driver", version: st.version ?? "0.73.0" },
      },
    });
    continue;
  }

  if (msg.method === "notifications/initialized") {
    if (initialized) clientReady = true;
    continue;
  }

  if (!initialized || !clientReady) {
    send({ jsonrpc: "2.0", id: msg.id, error: { code: -32002, message: "Server not initialized" } });
    continue;
  }

  if (msg.method !== "tools/call") {
    send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: `Method not found: ${msg.method}` } });
    continue;
  }

  const name = msg.params?.name ?? "";
  const args = msg.params?.arguments ?? {};
  fs.appendFileSync(CALLS_LOG, JSON.stringify({ name, arguments: args }) + "\n");

  if (name === "check_permissions") {
    if (st.statusError) {
      mcpRefused(msg.id, st.statusError.code ?? "PERM_DENIED", st.statusError.message ?? "permission denied");
      continue;
    }
    mcpOk(msg.id, st.permissions ?? { accessibility: true, screen_recording: true });
    continue;
  }

  if (name === "health_report") {
    mcpOk(
      msg.id,
      st.health ?? {
        schema_version: "1",
        platform: "darwin",
        driver_version: st.version ?? "0.73.0",
        overall: "ok",
        checks: [{ name: "binary_version", status: "pass", message: "cua-driver 0.73.0" }],
      },
    );
    continue;
  }

  if (name === "list_windows") {
    if (st.rawListWindows !== undefined) {
      mcpOk(msg.id, st.rawListWindows);
      continue;
    }
    const app = args.app;
    const matched = app ? st.windows.filter((w) => sameApp(w, app)) : st.windows;
    const windows = matched.map((w) => {
      const out = {
        window_id: widNum(w),
        pid: w.pid,
        app_name: w.app_name,
        title: w.title,
        is_on_screen: w.visible ?? true,
        minimized: w.minimized ?? false,
        focused: w.is_focused ?? false,
        accessible: w.accessible ?? true,
        z_index: w.is_focused ? 10 : 0,
      };
      if (w.bounds !== undefined) out.bounds = w.bounds;
      return out;
    });
    mcpOk(msg.id, { current_space_id: 1, windows });
    continue;
  }

  if (name === "get_window_state") {
    if (st.rawSnapshot !== undefined) {
      mcpOk(msg.id, st.rawSnapshot);
      continue;
    }
    const w = st.windows.find((win) => widNum(win) === Number(args.window_id));
    if (!w) {
      mcpRefused(msg.id, "window_id_not_found", `No window ${args.window_id}`);
      continue;
    }
    if (args.include_screenshot === true && args.include_accessibility_tree === false) {
      const { width = 320, height = 200 } = st.screenshot ?? {};
      const shade = ((st.counter ?? 0) * 40) % 256;
      const b64 = st.rawScreenshotBase64 ?? makePng(width, height, shade).toString("base64");
      mcpOk(
        msg.id,
        {
          pid: w.pid,
          window_id: widNum(w),
          app_name: w.app_name,
          window_title: w.title,
          screenshot_width: width,
          screenshot_height: height,
          screenshot_scale: 2.0,
          screenshot_mime_type: "image/png",
        },
        { content: [{ type: "image", mimeType: st.screenshotMime ?? "image/png", data: b64 }] },
      );
      continue;
    }

    st.seq = (st.seq ?? 0) + 1;
    const sid = `s${st.seq.toString(16).padStart(8, "0")}`;
    st.snapshots = { ...(st.snapshots ?? {}), [sid]: widStr(w) };
    saveState(st);

    mcpOk(msg.id, {
      snapshot_id: sid,
      pid: w.pid,
      window_id: widNum(w),
      app_name: w.app_name,
      window_title: w.title,
      elements_complete: true,
      truncated: false,
      elements: [
        {
          element_index: 0,
          depth: 0,
          role: "AXGroup",
          label: "Main",
          element_token: `${sid}:0`,
          enabled: true,
          actions: ["AXPress"],
          frame: { x: 0, y: 0, w: 320, h: 480 },
        },
        {
          element_index: 1,
          parent_index: 0,
          depth: 1,
          role: "AXButton",
          label: "Increment",
          element_token: `${sid}:1`,
          enabled: true,
          actions: ["AXPress"],
          frame: { x: 12, y: 40, w: 80, h: 28 },
        },
        {
          element_index: 2,
          parent_index: 0,
          depth: 1,
          role: "AXTextField",
          label: "Input",
          value: String(st.text ?? "initial"),
          element_token: `${sid}:2`,
          enabled: true,
          actions: ["AXConfirm"],
          frame: { x: 12, y: 80, w: 180, h: 28 },
        },
        {
          element_index: 3,
          parent_index: 0,
          depth: 1,
          role: "AXButton",
          label: "NoopButton",
          element_token: `${sid}:3`,
          enabled: true,
          actions: ["AXPress"],
          frame: { x: 12, y: 120, w: 80, h: 28 },
        },
      ],
      observations: [
        {
          role: "AXStaticText",
          parent_index: 0,
          depth: 1,
          label: "Display",
          value: String(st.counter ?? 0),
          frame: { x: 12, y: 8, w: 120, h: 24 },
        },
      ],
      tree_markdown: `[0] AXGroup "Main"\n  [1] AXButton "Increment"\n  [2] AXTextField "Input"="${st.text ?? "initial"}"\n  [3] AXButton "NoopButton"`,
    });
    continue;
  }

  if (name === "get_desktop_state") {
    const { width = 320, height = 200 } = st.screenshot ?? {};
    const shade = ((st.counter ?? 0) * 40) % 256;
    const b64 = makePng(width, height, shade).toString("base64");
    mcpOk(
      msg.id,
      {
        platform: "macos",
        display: "primary",
        screenshot_width: width,
        screenshot_height: height,
        screen_width: Math.max(1, Math.round(width / 2)),
        screen_height: Math.max(1, Math.round(height / 2)),
        scale_factor: 2.0,
        screenshot_mime_type: "image/png",
      },
      { content: [{ type: "image", mimeType: "image/png", data: b64 }] },
    );
    continue;
  }

  if (st.actionDelayMs) {
    await sleep(st.actionDelayMs);
  }

  if (st.rawActionReply !== undefined) {
    send({ jsonrpc: "2.0", id: msg.id, result: st.rawActionReply });
    continue;
  }

  const fresh = loadState();
  const tok = args.element_token;
  let receiver = null;
  if (typeof tok === "string") {
    const [sid, idx] = tok.split(":");
    const ownerWid = (fresh.snapshots ?? {})[sid];
    receiver = ownerWid ? fresh.windows.find((w) => widStr(w) === ownerWid) : null;
    if (!receiver || idx === "999") {
      mcpRefused(msg.id, "stale_element_token", "element_token is stale or unknown");
      continue;
    }
  } else if (args.window_id !== undefined || args.target?.window_id !== undefined) {
    const targetWid = Number(args.window_id ?? args.target?.window_id);
    receiver = fresh.windows.find((w) => widNum(w) === targetWid) ?? null;
    if (!receiver) {
      mcpRefused(msg.id, "window_id_not_found", "the target window is gone");
      continue;
    }
  } else if (args.pid !== undefined) {
    receiver = fresh.windows.find((w) => w.pid === args.pid) ?? null;
  }

  const mode = args.delivery_mode ?? "background";
  let effect = fresh.overrideEffect ?? "confirmed";
  let evidence = undefined;
  let escalation = undefined;

  if (name === "type_text" || name === "set_value") {
    fresh.text = String(args.text ?? args.value ?? "");
    fresh.counter = (fresh.counter ?? 0) + 1;
    evidence = [{ kind: "value_readback", detail: fresh.text }];
  } else if (name === "right_click") {
    fresh.counter = (fresh.counter ?? 0) + 1;
    evidence = [{ kind: "window_change", detail: "menu" }];
  } else if (typeof tok === "string" && tok.endsWith(":3")) {
    effect = fresh.overrideEffect ?? "unverifiable";
    if (effect === "suspected_noop") {
      escalation = { target: "foreground", reason: "suspected_noop" };
    }
  } else {
    fresh.counter = (fresh.counter ?? 0) + 1;
    if (!fresh.overrideEffect && name === "click" && typeof tok === "string") {
      effect = "unverifiable";
    }
  }

  fresh.delivered = [...(fresh.delivered ?? []), { name, arguments: args }];
  fresh.received = [...(fresh.received ?? []), receiver ? widStr(receiver) : null];
  saveState(fresh);

  if (name === "launch_app") {
    mcpOk(msg.id, { pid: 7777, name: args.name ?? args.bundle_id ?? "App", launch_state: "ready" });
    continue;
  }

  if (name === "bring_to_front" || name === "kill_app") {
    mcpOk(msg.id, {
      pid: receiver?.pid ?? Number(args.pid ?? 1000),
      name: receiver?.app_name ?? args.name ?? "App",
    });
    continue;
  }

  mcpOk(msg.id, {
    effect,
    route: mode === "foreground" ? "global_input" : "accessibility",
    delivery: {
      mode,
      delivered_count: effect === "refused" ? 0 : 1,
    },
    ...(evidence ? { evidence } : {}),
    ...(escalation ? { escalation, hint: "Retry in foreground mode if needed." } : {}),
  });
}
"#;

/// Builds a window entry for the MCP peer's live inventory (`id` must be numeric, e.g. `"10"`).
pub fn window(id: &str, app: &str, title: &str, pid: u32, focused: bool) -> Value {
    let numeric_id: u64 = id
        .strip_prefix("w-")
        .unwrap_or(id)
        .parse()
        .expect("window id in cua_driver_peer must be numeric");
    json!({
        "window_id": numeric_id,
        "id": numeric_id.to_string(),
        "app_name": app,
        "title": title,
        "pid": pid,
        "visible": true,
        "is_focused": focused,
        "accessible": true,
        "bounds": { "x": 0.0, "y": 0.0, "width": 800.0, "height": 600.0 },
    })
}

pub struct CuaDriverPeer {
    pub binary: PathBuf,
    state: PathBuf,
    calls_log: PathBuf,
    spawns_log: PathBuf,
}

impl CuaDriverPeer {
    pub fn start(dir: &Path, windows: Vec<Value>) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let binary = dir.join("cua-driver-peer.mjs");
        fs::write(&binary, PEER_SCRIPT).expect("write cua-driver peer");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))
            .expect("chmod cua-driver peer");
        let peer = Self {
            binary,
            state: dir.join("state.json"),
            calls_log: dir.join("calls.jsonl"),
            spawns_log: dir.join("spawns.jsonl"),
        };
        peer.write_state(&json!({ "windows": windows, "counter": 0, "text": "initial" }));
        fs::write(&peer.calls_log, "").expect("reset calls log");
        fs::write(&peer.spawns_log, "").expect("reset spawns log");
        peer
    }

    pub fn driver(&self) -> CuaDriver {
        CuaDriver::new(CuaDriverConfig {
            binary_path: Some(self.binary.clone()),
            timeout_ms: 10_000,
            ..CuaDriverConfig::test_isolated()
        })
    }

    pub fn state(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(&self.state).expect("read peer state"))
            .expect("peer state json")
    }

    fn write_state(&self, value: &Value) {
        fs::write(&self.state, serde_json::to_string(value).expect("encode"))
            .expect("write peer state");
    }

    pub fn update(&self, edit: impl FnOnce(&mut Value)) {
        let mut state = self.state();
        edit(&mut state);
        self.write_state(&state);
    }

    /// Delivered action invocations `{ "name": ..., "arguments": ... }`.
    pub fn delivered(&self) -> Vec<Value> {
        self.state()
            .get("delivered")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    /// Window IDs (`"10"`, `"20"`, or `None` for desktop/launch) that received each delivered action.
    pub fn received(&self) -> Vec<Option<String>> {
        self.state()
            .get("received")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every MCP `tools/call` `{ "name": ..., "arguments": ... }` received by the peer.
    pub fn calls(&self) -> Vec<Value> {
        fs::read_to_string(&self.calls_log)
            .expect("read calls log")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("call json"))
            .collect()
    }

    /// Every process spawn `{ "argv": [...], "home": ..., "pid": ... }`.
    pub fn spawns(&self) -> Vec<Value> {
        fs::read_to_string(&self.spawns_log)
            .expect("read spawns log")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("spawn json"))
            .collect()
    }
}
