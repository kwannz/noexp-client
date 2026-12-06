/**
 * 职责：覆盖 Phase 2 新增与加固的静态检查规则（Rules 1–8、10、12、13、22、23）的正反例自动化测试。
 * 边界与依赖：位于 `tests/`，仅在临时目录内构造真实文件夹具调用 `scripts/check*.mjs`，绝不修改用户真实环境或仓库文件。
 * 核心不变量/约束：每项新增或加固规则均验证“合法样本零误报 + 违规样本必阻断”，并保持文件 ≤1000 行。
 */

import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import {
  checkCoreLayerDirection,
  checkCrateDependencies,
  checkErrorSwallowingAndPlaceholders,
  checkFileLineLimits,
  checkFrontendFeatureIsolation,
  checkHandwrittenIpcTypes,
  checkHardcodedSecrets,
  checkHotpathSleep,
  checkProdMocks,
  checkRepoHygiene,
  checkTestOnlyPublicExports,
  checkUiInternalTerms,
  stripRustTestModules,
} from "../scripts/check.mjs";
import { checkErrorCodeMeanings } from "../scripts/check-error-codes.mjs";

async function withTmpRepo(prefix, fn) {
  const tmp = await mkdtemp(path.join(os.tmpdir(), prefix));
  const write = async (rel, content) => {
    const full = path.join(tmp, rel);
    await mkdir(path.dirname(full), { recursive: true });
    await writeFile(full, content, "utf8");
  };
  try {
    await fn(tmp, write);
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
}

test("stripRustTestModules ignores braces in strings/comments and handles stacked attributes", () => {
  const src = [
    "#[cfg(test)]",
    "#[allow(dead_code)]",
    "mod tests {",
    '    fn brace_in_str() { let _s = "{{{"; /* } */ }',
    "}",
    "pub fn real_prod() -> u8 { 1 }",
    "",
  ].join("\n");
  const stripped = stripRustTestModules(src);
  assert.equal(stripped[0], "");
  assert.equal(stripped[1], "");
  assert.equal(stripped[2], "");
  assert.equal(stripped[3], "");
  assert.equal(stripped[4], "");
  assert.equal(stripped[5], "pub fn real_prod() -> u8 { 1 }");
});

test("Rule 1 (file-size) covers bench/ and clients/, ignores bench/results/, and uses trailing-newline-safe line counts", async () => {
  await withTmpRepo("noexp-enforce-r1-", async (tmp, write) => {
    await write("src/exact.ts", "export const a = 1;\n".repeat(1000));
    await write("bench/results/report.mjs", "export const r = 1;\n".repeat(1010));
    assert.deepEqual((await checkFileLineLimits(tmp)).findings, []);

    await write("bench/too_big.mjs", "export const b = 1;\n".repeat(1001));
    await write("clients/too_big.mjs", "export const c = 1;\n".repeat(1001));
    const res = await checkFileLineLimits(tmp);
    assert.deepEqual(
      res.findings.map((f) => f.file).sort(),
      ["bench/too_big.mjs", "clients/too_big.mjs"],
    );
  });
});

test("Rule 2 (prod-mocks) blocks Mock/Stub/Fake in Rust and TS production code while sparing tests and comments", async () => {
  await withTmpRepo("noexp-enforce-r2-", async (tmp, write) => {
    await write(
      "crates/core/src/ok.rs",
      "// struct StubComment;\n#[cfg(test)]\nmod tests { struct MockHelper; }\n",
    );
    await write("crates/core/src/tests_ok.rs", "pub struct FakeTestOnly;\n");
    await write("src/core/bindings/MockBinding.ts", "export type MockBinding = string;\n");
    await write("src/features/a/ok.ts", "// class FakeComment {}\nexport const x = 'StubText';\n");
    assert.deepEqual((await checkProdMocks(tmp)).findings, []);

    await write("crates/core/src/bad.rs", "pub struct StubGateway;\npub enum FakeClock { A }\n");
    await write(
      "src/features/a/bad.ts",
      "export class FakeClient {}\nexport const stubData = 1;\nfunction mockRun() {}\n",
    );
    const res = await checkProdMocks(tmp);
    assert.equal(res.findings.length, 5);
    assert.deepEqual(
      res.findings.map((f) => `${f.file}:${f.line}`).sort(),
      [
        "crates/core/src/bad.rs:1",
        "crates/core/src/bad.rs:2",
        "src/features/a/bad.ts:1",
        "src/features/a/bad.ts:2",
        "src/features/a/bad.ts:3",
      ],
    );
  });
});

test("Rule 3 (crate-deps) forbids every keyring::Entry::new site and catches std/tokio::process module aliases", async () => {
  await withTmpRepo("noexp-enforce-r3-", async (tmp, write) => {
    await write("Cargo.toml", '[workspace]\nresolver = "2"\nmembers = ["crates/kernel", "crates/store", "crates/drivers", "crates/core"]\n');
    for (const [name, deps] of [
      ["kernel", ""],
      ["store", 'kernel = { path = "../kernel" }\n'],
      ["drivers", 'kernel = { path = "../kernel" }\n'],
      ["core", 'kernel = { path = "../kernel" }\n'],
    ]) {
      await write(`crates/${name}/Cargo.toml`, `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n${deps}`);
      await write(`crates/${name}/src/lib.rs`, "");
    }
    await write("crates/drivers/src/process.rs", "pub fn spawn() {}\n");
    await write("crates/drivers/src/ok.rs", "use std::process::{ExitStatus, Stdio};\n");
    await write("crates/store/src/secrets.rs", 'fn e() { let _ = keyring::Entry::new("s", "a"); }\n');
    const keychainFindings = (await checkCrateDependencies(tmp)).findings;
    assert.equal(keychainFindings.length, 1);
    assert.equal(keychainFindings[0].file, "crates/store/src/secrets.rs");
    assert.match(keychainFindings[0].message, /keyring calls are forbidden/);
    await write("crates/store/src/secrets.rs", "fn approved_boundary() {}\n");
    assert.deepEqual((await checkCrateDependencies(tmp)).findings, []);

    await write("crates/store/src/other.rs", 'fn bad() { let _ = keyring::Entry::new("s", "b"); }\n');
    await write("crates/store/src/secrets.rs", 'fn e1() { keyring::Entry::new("s", "a"); }\nfn e2() { keyring::Entry::new("s", "b"); }\n');
    await write("crates/core/src/alias.rs", "use std::process as proc_mod;\n");
    await write("crates/drivers/src/ssh.rs", "use tokio::{sync::Mutex, process as tp};\n");
    const res = await checkCrateDependencies(tmp);
    const files = res.findings.map((f) => `${f.file}:${f.line}`).sort();
    assert.ok(files.includes("crates/store/src/other.rs:1"), JSON.stringify(files));
    assert.ok(files.includes("crates/store/src/secrets.rs:2"), JSON.stringify(files));
    assert.ok(files.includes("crates/core/src/alias.rs:1"), JSON.stringify(files));
    assert.ok(files.includes("crates/drivers/src/ssh.rs:1"), JSON.stringify(files));
  });
});

test("Rule 4 (core-layers) catches single-file modules and depth-aware super:: chains", async () => {
  await withTmpRepo("noexp-enforce-r4-", async (tmp, write) => {
    await write("crates/core/src/guard/rules.rs", "use super::helper::ok;\n");
    await write("crates/core/src/run/exec.rs", "use super::super::guard::check;\n");
    assert.deepEqual((await checkCoreLayerDirection(tmp)).findings, []);

    await write("crates/core/src/guard.rs", "use super::tools::run;\n");
    await write("crates/core/src/guard/rules.rs", "use super::super::{run, tools};\n");
    const res = await checkCoreLayerDirection(tmp);
    assert.equal(res.findings.length, 3);
    assert.deepEqual(
      res.findings.map((f) => `${f.file}:${f.line}`).sort(),
      [
        "crates/core/src/guard.rs:1",
        "crates/core/src/guard/rules.rs:1",
        "crates/core/src/guard/rules.rs:1",
      ],
    );
  });
});

test("Rule 5 (handwritten-ipc-types) blocks bigint in generated src/core/bindings/*.ts", async () => {
  await withTmpRepo("noexp-enforce-r5-", async (tmp, write) => {
    await write("src/core/bindings/Ok.ts", "// bigint in comment is ok\nexport type Ok = { n: number };\n");
    assert.deepEqual((await checkHandwrittenIpcTypes(tmp)).findings, []);

    await write("src/core/bindings/Bad.ts", "export type Bad = { id: bigint };\n");
    const res = await checkHandwrittenIpcTypes(tmp);
    assert.equal(res.findings.length, 1);
    assert.equal(res.findings[0].file, "src/core/bindings/Bad.ts");
    assert.equal(res.findings[0].line, 1);
  });
});

test("Rule 6 (feature-isolation) enforces frontend 4-layer DAG, side-effect imports, and ignores comments", async () => {
  await withTmpRepo("noexp-enforce-r6-", async (tmp, write) => {
    await write("src/features/a/ok.ts", '// import from "@/features/b/x";\nimport { x } from "@/core/x";\nimport { y } from "@/ui/y";\n');
    await write("src/ui/ok.ts", 'import { x } from "@/core/x";\n');
    await write("src/core/ok.ts", 'import { u } from "./util";\n');
    assert.deepEqual((await checkFrontendFeatureIsolation(tmp)).findings, []);

    await write("src/features/a/bad.ts", 'import "@/features/b/side";\nimport { App } from "@/app/App";\n');
    await write("src/ui/bad.ts", 'import { s } from "@/features/a/store";\n');
    await write("src/core/bad.ts", 'import { s } from "../app/Shell";\n');
    const res = await checkFrontendFeatureIsolation(tmp);
    assert.deepEqual(
      res.findings.map((f) => `${f.file}:${f.line}`).sort(),
      [
        "src/core/bad.ts:1",
        "src/features/a/bad.ts:1",
        "src/features/a/bad.ts:2",
        "src/ui/bad.ts:1",
      ],
    );
  });
});

test("Rule 7 catches block-comment empty catch and Rule 8 catches rolling summary / Live Studio", async () => {
  await withTmpRepo("noexp-enforce-r7-r8-", async (tmp, write) => {
    await write("src/ok.ts", 'try { work(); } catch (e) { logWarn("m", "k", e); }\n');
    await write("src/features/a/view.tsx", "// Live Studio rolling summary\nexport const x = 'ok';\n");
    assert.deepEqual((await checkErrorSwallowingAndPlaceholders(tmp)).findings, []);
    assert.deepEqual((await checkUiInternalTerms(tmp)).findings, []);

    await write("src/bad.ts", "try { work(); } catch (e) { /* swallow */ }\n");
    await write(
      "src/core/i18n/catalog/demo.ts",
      'export const demoCatalog = { "demo.a": { en: "Open Live Studio rolling summary", zhCN: "滚动摘要", zhTW: "滾動摘要" } };\n',
    );
    const r7 = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.equal(r7.findings.length, 1);
    assert.equal(r7.findings[0].file, "src/bad.ts");

    const r8 = await checkUiInternalTerms(tmp);
    assert.equal(r8.findings.length, 4);
  });
});

test("Rule 10 (test-only-exports) masks strings/comments before indexing and parses export { ... }", async () => {
  await withTmpRepo("noexp-enforce-r10-", async (tmp, write) => {
    await write(
      "crates/core/src/lib.rs",
      'pub fn dead_in_str() {}\npub fn live_fn() {}\nfn caller() { let _s = "dead_in_str"; live_fn(); }\n',
    );
    await write(
      "src/a.ts",
      'function deadLocal() { return 1; }\nconst strOnly = 1;\nexport { deadLocal, type MyType };\nexport const deadNamed = 2;\nexport { strOnly as strAlias };\n',
    );
    await write("src/b.ts", 'const label = "deadNamed deadLocal strAlias";\nexport const ok = label;\n');
    await write("src/main.tsx", 'import { ok } from "./b";\nvoid ok;\n');

    const res = await checkTestOnlyPublicExports(tmp, stripRustTestModules);
    const hits = res.findings.map((f) => `${f.file}:${f.line}`).sort();
    assert.ok(hits.includes("crates/core/src/lib.rs:1"), JSON.stringify(hits));
    assert.ok(hits.includes("src/a.ts:3"), JSON.stringify(hits));
    assert.ok(hits.includes("src/a.ts:4"), JSON.stringify(hits));
    assert.ok(hits.includes("src/a.ts:5"), JSON.stringify(hits));
    assert.ok(!hits.some((h) => h.startsWith("src/b.ts:")), JSON.stringify(hits));
  });
});

test("Rule 12 (hotpath-sleep) checks agent_loop/turn_loop and imported sleep, without blocking streaming.rs", async () => {
  await withTmpRepo("noexp-enforce-r12-", async (tmp, write) => {
    await write("crates/core/src/run/streaming.rs", "async fn retry() { tokio::time::sleep(d).await; }\n");
    await write("crates/core/src/run/agent_loop.rs", "pub fn clean() {}\n");
    assert.deepEqual((await checkHotpathSleep(tmp, stripRustTestModules)).findings, []);

    await write("crates/core/src/run/agent_loop.rs", "use tokio::time::sleep;\nasync fn bad() { sleep(d).await; }\n");
    await write("crates/core/src/run/turn_loop.rs", "fn bad() { std::thread::sleep(d); }\n");
    const res = await checkHotpathSleep(tmp, stripRustTestModules);
    assert.ok(res.findings.some((f) => f.file === "crates/core/src/run/agent_loop.rs" && f.line === 1));
    assert.ok(res.findings.some((f) => f.file === "crates/core/src/run/agent_loop.rs" && f.line === 2));
    assert.ok(res.findings.some((f) => f.file === "crates/core/src/run/turn_loop.rs" && f.line === 1));
  });
});

test("Rule 13 (error-code-meaning) enforces canonical error code prefix allowlist", async () => {
  await withTmpRepo("noexp-enforce-r13-", async (tmp, write) => {
    await write("crates/core/src/ok.rs", 'fn ok() { let _ = ("NET-011", "HOK-001", "CMP-099"); }\n');
    assert.deepEqual((await checkErrorCodeMeanings(tmp, stripRustTestModules)).findings, []);

    await write("crates/core/src/bad.rs", 'fn bad() { let _ = "ZZZ-001"; }\n');
    const res = await checkErrorCodeMeanings(tmp, stripRustTestModules);
    assert.equal(res.findings.length, 1);
    assert.match(res.findings[0].message, /unregistered error code prefix 'ZZZ'/);
  });
});

test("Rule 22 (hardcoded-secrets) blocks real secrets while sparing ask-* identifiers and test fixtures", async () => {
  await withTmpRepo("noexp-enforce-r22-", async (tmp, write) => {
    const fakeSk = ["sk", "1234567890abcdefghij1234"].join("-");
    const fakeGhp = ["ghp", "1234567890abcdefghij1234"].join("_");
    const fakeAkia = ["AKIA", "0123456789ABCDEF"].join("");
    const pem = ["-----BEGIN ", "RSA PRIVATE KEY-----"].join("");

    await write("src/features/ask/AskBanner.tsx", 'export const id = "ask-allow-session-prefix-1234567890";\n');
    await write("tests/demo.test.mjs", `const k = "${fakeSk}";\nconst g = "${fakeGhp}_FAKE";\n`);
    await write("crates/app/src/ok.rs", `#[cfg(test)]\nmod tests { const K: &str = "${fakeSk}"; }\n`);
    await write("crates/kernel/tests/redact.rs", `const P: &str = "${pem}\\nFAKEline";\n`);
    assert.deepEqual((await checkHardcodedSecrets(tmp, stripRustTestModules)).findings, []);

    await write("src/leak.ts", `export const key = "${fakeSk}";\n`);
    await write("docs/leak.md", `token: ${fakeGhp}\naws: ${fakeAkia}\n`);
    await write("tests/real-pem.test.mjs", `const p = "${pem}";\n`);
    const res = await checkHardcodedSecrets(tmp, stripRustTestModules);
    assert.equal(res.findings.length, 4, JSON.stringify(res.findings));
    assert.deepEqual(
      res.findings.map((f) => f.file).sort(),
      ["docs/leak.md", "docs/leak.md", "src/leak.ts", "tests/real-pem.test.mjs"],
    );
  });
});

test("Rule 23 (repo-hygiene) enforces 0.1.0 version lock, bans stage-named production files, and caps AGENTS.md root prose", async () => {
  await withTmpRepo("noexp-enforce-r23-", async (tmp, write) => {
    await write("package.json", '{"name":"noexp","version":"0.1.0"}\n');
    await write("Cargo.toml", '[workspace.package]\nversion = "0.1.0"\n');
    await write("crates/desktop/tauri.conf.json", '{"version":"0.1.0"}\n');
    await write("crates/store/src/migrations/v053_demo.rs", "pub fn apply() {}\n");
    await write("AGENTS.md", `${"# rule\n".repeat(30)}`);
    assert.deepEqual((await checkRepoHygiene(tmp)).findings, []);

    await write("package.json", '{"name":"noexp","version":"0.2.0"}\n');
    await write("Cargo.toml", '[workspace.package]\nversion = "0.2.0"\n');
    await write("crates/desktop/tauri.conf.json", '{"version":"0.2.0"}\n');
    await write("src/stage5_panel.tsx", "export const x = 1;\n");
    await write("crates/core/src/round3_fix.rs", "pub fn f() {}\n");
    await write("AGENTS.md", `${"# rule\n".repeat(31)}`);
    const res = await checkRepoHygiene(tmp);
    assert.equal(res.findings.length, 6, JSON.stringify(res.findings));
    assert.deepEqual(
      res.findings.map((f) => f.file).sort(),
      [
        "AGENTS.md",
        "Cargo.toml",
        "crates/core/src/round3_fix.rs",
        "crates/desktop/tauri.conf.json",
        "package.json",
        "src/stage5_panel.tsx",
      ],
    );
    assert.match(
      res.findings.find((f) => f.file === "AGENTS.md").message,
      /31 lines \(limit 30\)/,
    );

    // Byte budget exceeded even when line count <= 30
    await write("AGENTS.md", `# root\n${"a".repeat(3501)}\n`);
    const overBytes = await checkRepoHygiene(tmp);
    const agentsFindings = overBytes.findings.filter((f) => f.file === "AGENTS.md");
    assert.equal(agentsFindings.length, 1, JSON.stringify(agentsFindings));
    assert.match(agentsFindings[0].message, /bytes \(limit 3500\)/);
  });
});
