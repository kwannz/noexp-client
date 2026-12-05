// 职责：回归实际 WebSocket 握手失败后 SSE 回退的用户通知。
// 边界与依赖：复用百场景实际 pi、协议网关、服务和临时 HOME。
// 核心不变量：回退必须正常完成并产生真实 NET-015 非终态提示。
import test from "node:test";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { wsFallback } from "../bench/scenarios-100/lib/streaming.mjs";

test("BENCH-100-WS-01 real pi SSE fallback delivers NET-015 and completes", { timeout: 60000 }, async t => {
  const scratch = await mkdtemp(path.join(os.tmpdir(), "noexp-ws-fallback-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const previous = process.env.HOME;
  process.env.HOME = scratch;
  deferCleanup(t, () => { if (previous === undefined) delete process.env.HOME; else process.env.HOME = previous; });
  await wsFallback({ id: "WS_FALLBACK_REGRESSION", scratch, dir: scratch, relative: scratch });
});
