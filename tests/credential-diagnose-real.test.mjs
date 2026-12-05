// 职责：以真实 server 与本机网关执行凭据诊断的 T5 回归。
// 边界与依赖：共享正式基准场景、临时目录与实际 HTTP，不替换存储或诊断对象。
// 核心不变量：凭据文件失败必须保留错误，网关不得使用旧缓存绕过失败。
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { Scorecard } from "../bench/lib/scorecard.mjs";
import { checkT5DiagnoseCredentialTruth } from "../bench/scenarios/truthfulness.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

test("[STO-NO-KEYCHAIN-01] real diagnose reports file operations and blocks stale gateway authentication", async (t) => {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-credential-diagnose-"));
  t.after(() => rm(tmpRoot, { recursive: true, force: true }));
  const distDir = path.join(tmpRoot, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Credential diagnosis</title>");
  const card = new Scorecard();
  const out = {};
  await checkT5DiagnoseCredentialTruth({ tmpRoot, distDir, binary: serverBinary().path }, card, out);
  assert.equal(card.summary().scored.fail, 0, JSON.stringify(out));
  assert.equal(card.summary().scored.pass, 1);
  assert.equal(out.T5.freshAuthentication, true);
  assert.equal(out.T5.file.mode, "0600");
});
