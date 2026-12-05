// 职责：验证并行委派基准区分 worker 与 verifier 并正确观察隔离写入。
// 边界与依赖：执行原 H 组真实 server/pi/Git 场景，网关使用实际 HTTP 协议对端。
// 核心不变量：保留两 worker 并发、逆序完成、原调用序返回及父子权限一致断言。
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { runDelegation } from "../bench/scenarios/delegation.mjs";
import { Scorecard } from "../bench/lib/scorecard.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("APP-QA-DELEGATE-PROTOCOL-01 H3 and H4 observe actual worker ordering and verified worktree delivery", { timeout: 180000 }, async (t) => {
  const tmpRoot = await mkdtemp(path.join(os.tmpdir(), "noexp-delegation-benchmark-"));
  deferCleanup(t, () => rm(tmpRoot, { recursive: true, force: true }));
  await writeFile(path.join(tmpRoot, "index.html"), "<!doctype html><title>delegation benchmark</title>");
  const card = new Scorecard(), raw = {};
  await runDelegation({ tmpRoot, distDir: tmpRoot, binary: serverBinary().path, card, raw });
  const rows = card.rows.filter((row) => ["H3", "H4"].includes(row.id));
  assert.equal(rows.length, 2);
  assert.deepEqual(rows.map((row) => row.status), ["PASS", "PASS"], JSON.stringify({ rows, parallel: raw.H.parallel, grounding: raw.H.grounding }));
});
