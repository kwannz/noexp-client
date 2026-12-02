//! A local program speaking the `agent-desktop` 1.3.1 JSON envelope protocol for Rust tests.
//!
//! The real `AgentDesktopDriver` spawns it as its executable, so every call crosses a real
//! process boundary. Tests steer what the "desktop" looks like by rewriting a JSON state file:
//! `windows` (the live window list), `screenshot` (`width`/`height` of the PNG it renders),
//! `actionDelayMs` (how long an input action takes) and `rawListWindows` (verbatim
//! `list-windows` data, for malformed-protocol cases). Each invocation's argv is logged.
//! Like agent-desktop, a ref (`@<snapshot>:eN`) stays pinned to the window its snapshot read,
//! and `snapshot --root <ref>` reads that window; each delivered action records the window
//! that received it (`received`; `null` for raw screen coordinates, launch and close).
//! The PNG it returns is a real image whose colour follows the number of delivered actions,
//! so two captures are byte-identical exactly when nothing was delivered between them.
#![allow(dead_code)]
use std::fs;
use std::path::{Path, PathBuf};

use drivers::{AgentDesktopConfig, AgentDesktopDriver};
use serde_json::{json, Value};

const PEER_SCRIPT: &str = r#"#!/usr/bin/env node
import fs from "node:fs";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const STATE_FILE = fileURLToPath(new URL("./state.json", import.meta.url));
const ARGV_LOG = fileURLToPath(new URL("./argv.log", import.meta.url));
const rawArgs = process.argv.slice(2);
fs.appendFileSync(ARGV_LOG, JSON.stringify(rawArgs) + "\n");
const state = JSON.parse(fs.readFileSync(STATE_FILE, "utf8"));
const save = () => fs.writeFileSync(STATE_FILE, JSON.stringify(state));
const headed = rawArgs.includes("--headed");
const args = rawArgs.filter((a) => a !== "--headed");
const cmd = args[0] ?? "";
const flag = (name) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
const reply = (ok, data, error) => {
  const out = Buffer.from(JSON.stringify(ok ? { version: "2.6", ok, command: cmd, data } : { version: "2.6", ok, command: cmd, error }) + "\n");
  for (let off = 0; off < out.length;) {
    try { off += fs.writeSync(1, out, off); } catch (err) { if (err.code !== "EAGAIN") throw err; }
  }
  process.exit(ok ? 0 : 1);
};
const sameApp = (w, app) => w.app_name.toLowerCase() === app.toLowerCase() || w.bundle_id === app;
const refWindow = (ref) => {
  const sid = /^@([^:]+):/.exec(ref ?? "")?.[1];
  const wid = sid ? (state.snapshots ?? {})[sid] : undefined;
  return wid ? state.windows.find((w) => w.id === wid) : undefined;
};
const pickWindow = () => {
  if (flag("--root")) return refWindow(flag("--root"));
  const wid = flag("--window-id"), app = flag("--app");
  if (wid) return state.windows.find((w) => w.id === wid);
  if (app) {
    const all = state.windows.filter((w) => sameApp(w, app));
    return all.find((w) => w.is_focused) ?? all[0];
  }
  return state.windows.find((w) => w.is_focused);
};

const CRC = new Int32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c;
});
const crc32 = (buf) => { let c = -1; for (const b of buf) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ -1) >>> 0; };
const chunk = (type, data) => {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
};
const png = (width, height, shade) => {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0); ihdr.writeUInt32BE(height, 4); ihdr[8] = 8; ihdr[9] = 2;
  const row = Buffer.alloc(1 + width * 3);
  for (let x = 0; x < width; x++) row.set([shade, 255 - shade, (x * 7) & 0xff], 1 + x * 3);
  const raw = Buffer.concat(Array.from({ length: height }, () => row));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0)),
  ]);
};

if (cmd === "status") {
  reply(true, {
    version: "1.3.1", platform: "macos",
    permissions: state.permissions ?? { accessibility: { state: "granted" }, screen_recording: { state: "granted" }, automation: { state: "unknown" } },
    supported_surfaces: ["window", "menu", "dock"],
  });
}
if (cmd === "list-windows") {
  if (state.rawListWindows !== undefined) reply(true, state.rawListWindows);
  const app = flag("--app");
  const list = app ? state.windows.filter((w) => sameApp(w, app)) : state.windows;
  if (app && list.length === 0) reply(false, null, { code: "APP_NOT_FOUND", message: `No running application matches '${app}'` });
  reply(true, list.map(({ bundle_id, ...w }) => w));
}
if (cmd === "snapshot") {
  const w = pickWindow();
  if (!w) reply(false, null, { code: "WINDOW_NOT_FOUND", message: "no such window" });
  state.seq = (state.seq ?? 0) + 1;
  const sid = `s${state.seq}`;
  state.snapshots = { ...(state.snapshots ?? {}), [sid]: w.id }; save();
  reply(true, {
    app: w.app_name, window: { id: w.id, title: w.title }, snapshot_id: sid, complete: true, ref_count: 1,
    tree: { role: "window", name: w.title, children: [
      { role: "statictext", name: "Display", value: String(state.counter ?? 0) },
      { role: "button", name: "Increment", ref_id: `@${sid}:e1` },
    ] },
  });
}
if (cmd === "screenshot") {
  if (!flag("--screen") && !pickWindow()) reply(false, null, { code: "WINDOW_NOT_FOUND", message: "no such window" });
  const { width = 320, height = 200 } = state.screenshot ?? {};
  const shade = ((state.counter ?? 0) * 40) % 256;
  reply(true, { format: "png", width, height, scale_factor: 2.0, data: png(width, height, shade).toString("base64") });
}
if (state.actionDelayMs) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, state.actionDelayMs);
const refArg = args.find((a) => a.startsWith("@"));
const windowed = refArg !== undefined || cmd === "press" || cmd === "focus-window";
const receiver = !windowed ? null : (refArg !== undefined ? refWindow(refArg) : pickWindow());
if (windowed && !receiver) reply(false, null, { code: "STALE_REF", message: "the target window is gone" });
state.counter = (state.counter ?? 0) + 1;
state.delivered = [...(state.delivered ?? []), rawArgs];
state.received = [...(state.received ?? []), receiver ? receiver.id : null];
save();
reply(true, { disposition: { delivery: headed ? "physical" : "semantic", retry: "unsafe" } });
"#;

/// A window entry in the peer's live window list.
pub fn window(id: &str, app: &str, title: &str, pid: u32, focused: bool) -> Value {
    json!({
        "id": id, "app_name": app, "title": title, "pid": pid, "visible": true,
        "is_focused": focused, "accessible": true,
        "bounds": {"x": 0.0, "y": 0.0, "width": 800.0, "height": 600.0},
    })
}

pub struct DesktopPeer {
    pub binary: PathBuf,
    state: PathBuf,
    argv: PathBuf,
}

impl DesktopPeer {
    /// Writes the peer into `dir` with the given live windows.
    pub fn start(dir: &Path, windows: Vec<Value>) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let binary = dir.join("agent-desktop-peer.mjs");
        fs::write(&binary, PEER_SCRIPT).expect("write desktop peer");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))
            .expect("chmod desktop peer");
        let peer = Self {
            binary,
            state: dir.join("state.json"),
            argv: dir.join("argv.log"),
        };
        peer.write_state(&json!({"windows": windows, "counter": 0}));
        fs::write(&peer.argv, "").expect("reset argv log");
        peer
    }

    pub fn driver(&self) -> AgentDesktopDriver {
        AgentDesktopDriver::new(AgentDesktopConfig {
            binary_path: Some(self.binary.clone()),
            timeout_ms: 10_000,
            ..AgentDesktopConfig::test_isolated()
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

    /// Edits the peer's state between driver calls.
    pub fn update(&self, edit: impl FnOnce(&mut Value)) {
        let mut state = self.state();
        edit(&mut state);
        self.write_state(&state);
    }

    /// Input actions the peer actually delivered, in order, as argv lists.
    pub fn delivered(&self) -> Vec<Vec<String>> {
        serde_json::from_value(self.state()["delivered"].clone()).unwrap_or_default()
    }

    /// The window that received each delivered action (`None` for raw screen coordinates, launch and close).
    pub fn received(&self) -> Vec<Option<String>> {
        serde_json::from_value(self.state()["received"].clone()).unwrap_or_default()
    }

    /// Every argv the driver invoked the peer with.
    pub fn calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(&self.argv)
            .expect("read argv log")
            .lines()
            .map(|line| serde_json::from_str(line).expect("argv json"))
            .collect()
    }
}
