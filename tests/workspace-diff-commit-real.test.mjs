// 职责：回归 Git 提及中最近提交来源与实际工作区差异。
// 边界与依赖：复用百场景真实 Git 工作区、应用服务和临时 HOME。
// 核心不变量：提交标识从实际仓库读取，旧正文和新正文均由真实差异生成。
import test from "node:test";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { contextProbe } from "../bench/scenarios-100/lib/context.mjs";

test("BENCH-100-GIT-01 Git mention identifies the real latest commit and dirty text", { timeout: 60000 }, async t => {
  const scratch = await mkdtemp(path.join(os.tmpdir(), "noexp-mention-git-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  const previous = process.env.HOME;
  process.env.HOME = scratch;
  deferCleanup(t, () => { if (previous === undefined) delete process.env.HOME; else process.env.HOME = previous; });
  await contextProbe({ id: "GIT_CONTEXT_REGRESSION", scratch, dir: scratch, relative: scratch }, "diff");
});
