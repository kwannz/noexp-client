//! macOS 沙箱测试的真实管道协议探针；仅供 pi_sandbox_tests 使用。

use drivers::pi::PiProcess;
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

pub(super) const PROBER_SCRIPT: &str = r#"#!/usr/bin/env python3
import json, os, sys
for raw in sys.stdin.buffer:
    req = json.loads(raw.decode("utf-8"))
    op, target = req.get("op", "read"), req.get("target")
    try:
        if op == "read":
            with open(target, "rb") as f:
                res = {"ok": True, "data": f.read().decode("utf-8", "replace")}
        elif op == "listdir":
            res = {"ok": True, "entries": os.listdir(target)}
        elif op == "write":
            with open(target, "wb") as f:
                f.write(b"WRITTEN")
            res = {"ok": True}
        else:
            res = {"ok": False, "err": "unknown op"}
    except Exception as exc:
        res = {"ok": False, "err": str(exc)}
    out = {"id": req.get("id"), "type": "response", "command": req.get("type"), "success": True, "data": res}
    sys.stdout.buffer.write(json.dumps(out).encode("utf-8") + b"\n")
    sys.stdout.buffer.flush()
"#;

pub(super) async fn probe(proc: &PiProcess, op: &str, path: &Path) -> Value {
    let target = path.to_string_lossy().into_owned();
    proc.send_command(
        "probe",
        json!({ "op": op, "target": target }),
        Duration::from_secs(5),
    )
    .await
    .expect("probe rpc")
    .data
    .unwrap_or(Value::Null)
}
