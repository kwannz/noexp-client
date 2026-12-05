// 职责：验证 S1/T5 的凭据文件观测实际区分权限、文件类型和缺失。
// 边界与依赖：只在独立临时目录创建文件，调用正式基准观测函数。
// 核心不变量：不把符号链接或错误权限报告成普通 0600 凭据文件。
import test from "node:test";
import assert from "node:assert/strict";
import { chmod, mkdtemp, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { credentialFileState } from "../bench/lib/credential-file.mjs";

test("[STO-NO-KEYCHAIN-01] benchmark observes actual credential file permissions and rejects symlinks", { skip: process.platform === "win32" }, async (t) => {
  const root = await mkdtemp(path.join(tmpdir(), "noexp-credential-observation-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const secret = path.join(root, ".noexp_secret");
  assert.throws(() => credentialFileState(root), { code: "ENOENT" });
  await writeFile(secret, "test-owned", { mode: 0o600 });
  assert.deepEqual(credentialFileState(root), { regularFile: true, mode: "0600" });
  await chmod(secret, 0o640);
  assert.deepEqual(credentialFileState(root), { regularFile: true, mode: "0640" });
  await rm(secret);
  const target = path.join(root, "actual");
  await writeFile(target, "test-owned", { mode: 0o600 });
  await symlink(target, secret);
  assert.equal(credentialFileState(root).regularFile, false);
});
