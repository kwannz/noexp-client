// 职责：回归受管 Streamable HTTP 插件在真实 pi 沙箱中的发现与调用。
// 边界与依赖：复用百场景实际算术插件、release/debug 服务和临时 HOME。
// 核心不变量：算术结果确实来自 HTTP tools/call，不读取或创建 MCP OAuth 凭据。
import test from "node:test";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { httpMcp } from "../bench/scenarios-100/lib/plugins.mjs";

test("BENCH-100-MCP-01 anonymous HTTP MCP discovers and computes through the real confined pi", { timeout: 60000 }, async t => {
  const scratch = await mkdtemp(path.join(os.tmpdir(), "noexp-http-mcp-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const previous = process.env.HOME;
  process.env.HOME = scratch;
  deferCleanup(t, () => { if (previous === undefined) delete process.env.HOME; else process.env.HOME = previous; });
  await httpMcp({ id: "MCP_HTTP_REGRESSION", scratch, dir: scratch, relative: scratch });
});
