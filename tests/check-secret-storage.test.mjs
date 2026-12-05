// 职责：验证生产代码不能重新引入系统钥匙串调用。
// 边界与依赖：对临时 Cargo 工作区运行真实能力边界检查，不访问用户凭据。
// 核心不变量：所有生产 crate 一律拒绝 keyring 调用，测试模块不计入生产代码。
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { checkCrateDependencies } from "../scripts/check.mjs";

test("[STO-NO-KEYCHAIN-01] production keyring capability is forbidden even inside the credential store", async (t) => {
  const root = await mkdtemp(path.join(tmpdir(), "noexp-secret-boundary-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const source = path.join(root, "crates/store/src");
  await mkdir(source, { recursive: true });
  await writeFile(path.join(root, "Cargo.toml"), '[workspace]\nresolver="2"\nmembers=["crates/store"]\n');
  await writeFile(path.join(root, "crates/store/Cargo.toml"), '[package]\nname="store"\nversion="0.1.0"\nedition="2021"\n');
  await writeFile(path.join(source, "lib.rs"), "mod secrets;\n");
  for (const sourceCode of [
    'fn secret() { let _ = keyring::Entry::new("service", "account"); }',
    'use keyring::{Entry};\nfn secret() { let _ = Entry::new("service", "account"); }',
  ]) {
    await writeFile(path.join(source, "secrets.rs"), sourceCode);
    const result = await checkCrateDependencies(root);
    assert.equal(result.findings.length, 1, sourceCode);
    assert.equal(result.findings[0].file, "crates/store/src/secrets.rs");
    assert.match(result.findings[0].message, /keyring/);
  }
  await writeFile(path.join(source, "secrets.rs"), '#[cfg(test)]\nmod tests { fn probe() { let _ = keyring::Entry::new("s", "a"); } }\n');
  assert.deepEqual((await checkCrateDependencies(root)).findings, []);
  await writeFile(path.join(root, "crates/store/Cargo.toml"), '[package]\nname="store"\nversion="0.1.0"\nedition="2021"\n[dependencies]\ncredential-access={package="keyring",version="3"}\n');
  const dependency = await checkCrateDependencies(root);
  assert.equal(dependency.findings.length, 1, "an aliased dependency must not restore OS credential access");
  assert.match(dependency.findings[0].message, /keyring/);
});
