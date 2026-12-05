// 职责：验证静态检查入口和各阻断规则的检测行为。
// 边界与依赖：将临时源码工作区交给正式检查器，不把源码字面匹配当作产品行为测试。
// 核心不变量：有效仓库通过，构造违规被对应规则拒绝，原有阈值保持不变。
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import {
  checkCoreLayerDirection,
  checkCrateDependencies,
  checkErrorSwallowingAndPlaceholders,
  checkFileLineLimits,
  checkFrontendFeatureIsolation,
  checkHandwrittenIpcTypes,
  checkProdMocks,
  checkUiInternalTerms,
  checkGlossaryCodeTerms,
  checkTestOnlyPublicExports,
  checkTestTruthfulness,
  checkMotionTransitions,
  stripRustTestModules,
  runAllChecks,
} from "../scripts/check.mjs";
import { checkErrorCodeMeanings } from "../scripts/check-error-codes.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");

/** A real cargo workspace under `root/crates/<name>`; `crates` maps each member to the manifest text after `[package]`. */
async function writeCargoWorkspace(root, crates) {
  const names = Object.keys(crates);
  await writeFile(
    path.join(root, "Cargo.toml"),
    `[workspace]\nresolver = "2"\nmembers = [${names.map((n) => `"crates/${n}"`).join(", ")}]\n`,
  );
  for (const name of names) {
    await mkdir(path.join(root, "crates", name, "src"), { recursive: true });
    await writeFile(
      path.join(root, "crates", name, "Cargo.toml"),
      `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n${crates[name]}`,
    );
    await writeFile(path.join(root, "crates", name, "src", "lib.rs"), "", { flag: "a" });
  }
}

/** Rule 18 fails when no kernel port trait exists; fixtures that expect a passing check need one. */
async function writeKernelPortFixture(root) {
  await mkdir(path.join(root, "crates", "kernel", "src"), { recursive: true });
  await writeFile(
    path.join(root, "crates", "kernel", "src", "ports.rs"),
    "pub trait Store: Send + Sync {\n    fn get(&self) -> u8;\n}\n",
  );
}

test("pnpm check CLI enforces all 8 Stage 3 gates with 0 errors and 0 warnings on current repository", async () => {
  const { stdout } = await execFileAsync(process.execPath, [scriptPath, "--json"], {
    cwd: path.resolve("."),
  });
  const report = JSON.parse(stdout);
  assert.equal(report.stage, 3);
  assert.equal(report.mode, "stage3-enforced");
  assert.equal(report.totalErrors, 0, "current repository must have zero blocking errors");
  assert.equal(report.totalWarnings, 0, "current repository must have zero warnings");
  assert.equal(report.totalFindings, 0, "all 8 checks must report 0 findings");
  for (const [key, check] of Object.entries(report.checks)) {
    assert.equal(check.status, "active", `${key} must be active`);
    assert.equal(check.severity, "error", `${key} must be ENFORCED (error) in Stage 3`);
    assert.equal(check.findings.length, 0, `${key} must have 0 findings`);
  }
});

test("pnpm check CLI blocks (exit code 1) on all 8 Stage 3 enforced gates without --strict", async () => {
  const tmpFileSize = await mkdtemp(path.join(os.tmpdir(), "noexp-check-size-"));
  const tmpMock = await mkdtemp(path.join(os.tmpdir(), "noexp-check-mock-"));
  const tmpProc = await mkdtemp(path.join(os.tmpdir(), "noexp-check-proc-"));
  const tmpCoreLayer = await mkdtemp(path.join(os.tmpdir(), "noexp-check-layer-"));
  const tmpIpc = await mkdtemp(path.join(os.tmpdir(), "noexp-check-ipc-"));
  const tmpFeature = await mkdtemp(path.join(os.tmpdir(), "noexp-check-feature-"));
  const tmpSwallow = await mkdtemp(path.join(os.tmpdir(), "noexp-check-swallow-"));
  const tmpUiTerm = await mkdtemp(path.join(os.tmpdir(), "noexp-check-uiterm-"));
  try {
    // 1. Oversized file must fail by default
    await mkdir(path.join(tmpFileSize, "src"), { recursive: true });
    await writeFile(path.join(tmpFileSize, "src", "oversized.ts"), "export const x = 1;\n".repeat(1005));
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpFileSize }),
      (err) => err.code === 1,
      "file >1000 lines must exit 1 without --strict"
    );

    // 2. Production Mock* struct must fail by default
    await mkdir(path.join(tmpMock, "crates", "core", "src"), { recursive: true });
    await writeFile(
      path.join(tmpMock, "crates", "core", "src", "driver.rs"),
      "pub struct MockLeak;\n"
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpMock }),
      (err) => err.code === 1,
      "production Mock* struct must exit 1 without --strict"
    );

    // 3. Process spawning outside `drivers` must fail by default (Rule 2)
    await mkdir(path.join(tmpProc, "crates", "core", "src"), { recursive: true });
    await writeFile(path.join(tmpProc, "crates", "core", "Cargo.toml"), `[package]\nname = "core"\n`);
    await writeFile(
      path.join(tmpProc, "crates", "core", "src", "bad_spawn.rs"),
      `pub fn launch() { let _c = std::process::Command::new("sh"); }\n`
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpProc }),
      (err) => err.code === 1,
      "std::process::Command outside drivers must exit 1 without --strict"
    );

    // 4. Upward call in crates/core (tools -> run) must fail by default (Rule 3)
    await mkdir(path.join(tmpCoreLayer, "crates", "core", "src", "tools"), { recursive: true });
    await writeFile(
      path.join(tmpCoreLayer, "crates", "core", "src", "tools", "bad.rs"),
      `use crate::run::runner::HarnessRunner;\n`
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpCoreLayer }),
      (err) => err.code === 1,
      "upward crate::run import from tools must exit 1 without --strict"
    );

    // 4b. Legacy hand-written src/types/ipc.ts must fail by default (A-04)
    await mkdir(path.join(tmpIpc, "src", "types"), { recursive: true });
    await writeFile(path.join(tmpIpc, "src", "types", "ipc.ts"), "export type HandWritten = string;\n");
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpIpc }),
      (err) => err.code === 1,
      "hand-written src/types/ipc.ts must exit 1 without --strict"
    );

    // 4c. Frontend sibling feature cross-import must fail by default (Rule 4)
    await mkdir(path.join(tmpFeature, "src", "features", "chat"), { recursive: true });
    await mkdir(path.join(tmpFeature, "src", "features", "sidebar"), { recursive: true });
    await writeFile(
      path.join(tmpFeature, "src", "features", "chat", "bad.ts"),
      `import { Sidebar } from "@/features/sidebar/Sidebar";\nexport const x = Sidebar;\n`
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpFeature }),
      (err) => err.code === 1,
      "sibling feature cross-import must exit 1 without --strict"
    );

    // 5. Error swallowing / discarded return value must fail by default (Rule 13/14)
    await mkdir(path.join(tmpSwallow, "crates", "app", "src"), { recursive: true });
    await writeFile(
      path.join(tmpSwallow, "crates", "app", "src", "bad.rs"),
      "pub fn f() { let _ = 1; }\n"
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpSwallow }),
      (err) => err.code === 1,
      "error swallowing must exit 1 by default in Stage 3"
    );

    // 6. UI forbidden/deprecated term must fail by default (Sec 3)
    await mkdir(path.join(tmpUiTerm, "src", "features", "chat"), { recursive: true });
    await writeFile(
      path.join(tmpUiTerm, "src", "features", "chat", "Bad.tsx"),
      `export const Bad = () => <div>Welcome to Prism HITL</div>;\n`
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpUiTerm }),
      (err) => err.code === 1,
      "forbidden UI term must exit 1 by default in Stage 3"
    );
  } finally {
    await rm(tmpFileSize, { recursive: true, force: true });
    await rm(tmpMock, { recursive: true, force: true });
    await rm(tmpProc, { recursive: true, force: true });
    await rm(tmpCoreLayer, { recursive: true, force: true });
    await rm(tmpIpc, { recursive: true, force: true });
    await rm(tmpFeature, { recursive: true, force: true });
    await rm(tmpSwallow, { recursive: true, force: true });
    await rm(tmpUiTerm, { recursive: true, force: true });
  }
});

test("check scanners accurately detect synthetic violations across all 8 rule groups", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-test-"));
  try {
    // 1. File size > 1000 lines (including crates/tests and temporary exemption check)
    await mkdir(path.join(tmp, "src", "lib"), { recursive: true });
    await mkdir(path.join(tmp, "src", "types"), { recursive: true });
    await mkdir(path.join(tmp, "crates", "core", "tests"), { recursive: true });
    await writeFile(path.join(tmp, "src", "huge.ts"), "export const x = 1;\n".repeat(1005));
    await writeFile(path.join(tmp, "crates", "core", "tests", "huge_test.rs"), "// line\n".repeat(1005));
    await writeFile(path.join(tmp, "src", "lib", "tauri.ts"), "// exempt\n".repeat(1005));
    await writeFile(path.join(tmp, "src", "types", "ipc.ts"), "export type Old = string;\n");

    // 2. Crate dependency allowlist + process spawn outside drivers (allowed inside drivers & #[cfg(test)])
    await mkdir(path.join(tmp, "crates", "core", "src", "tools"), { recursive: true });
    await mkdir(path.join(tmp, "crates", "drivers", "src"), { recursive: true });
    await writeCargoWorkspace(tmp, {
      kernel: "",
      store: "",
      core: `\n[dependencies]\nkernel = { path = "../kernel" }\nstore = { path = "../store" }\nreqwest = "0.12"\n`,
      drivers: `\n[dependencies]\nkernel = { path = "../kernel" }\n`,
    });
    await writeFile(
      path.join(tmp, "crates", "core", "src", "tools", "bad_tool.rs"),
      [
        `use crate::run::events::emit_phase;`,
        `pub fn spawn_bad() { let _x = tokio::process::Command::new("ls"); }`,
        `#[cfg(test)]`,
        `mod tests { fn ok() { let _c = std::process::Command::new("echo"); } }`,
      ].join("\n")
    );
    await writeFile(
      path.join(tmp, "crates", "drivers", "src", "process.rs"),
      `pub fn ok_spawn() { let _c = tokio::process::Command::new("ssh"); }\n`
    );

    // 3. Frontend features/ cross-import violation
    await mkdir(path.join(tmp, "src", "features", "chat"), { recursive: true });
    await mkdir(path.join(tmp, "src", "features", "sidebar"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "features", "chat", "index.ts"),
      `import { Sidebar } from "../sidebar/Sidebar";\nimport { foo } from "@/features/models/store";\n`
    );

    // 4 & 5. Production Mock*, error swallowing, placeholder, debug output (ignoring #[cfg(test)])
    await mkdir(path.join(tmp, "crates", "app", "src"), { recursive: true });
    await writeFile(
      path.join(tmp, "crates", "app", "src", "sample.rs"),
      [
        "pub struct MockRunner;",
        "pub fn bad() {",
        "  let _ = do_thing();",
        "  println!(\"debug\");",
        "  todo!();",
        "}",
        "#[cfg(test)]",
        "mod tests {",
        "  struct MockOkInTest;",
        "  fn ok_in_tests() { let _ = 1; println!(\"ok\"); }",
        "}",
      ].join("\n")
    );
    await writeFile(
      path.join(tmp, "src", "bad.ts"),
      "try { x(); } catch (e) {}\nconsole.log('hi');\n"
    );

    // 6. UI internal terms (including src/lib/i18n/)
    await mkdir(path.join(tmp, "src", "components"), { recursive: true });
    await mkdir(path.join(tmp, "src", "lib", "i18n"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "components", "Panel.tsx"),
      `export const Panel = () => <button title="Test HITL">Prism harness offload</button>;\n`
    );
    await writeFile(
      path.join(tmp, "src", "lib", "i18n", "en.ts"),
      `export const en = {\n  "ask.key": "Prism Studio",\n};\n`
    );

    const fileSize = await checkFileLineLimits(tmp);
    assert.equal(
      fileSize.findings.length,
      3,
      "huge.ts, huge_test.rs, and src/lib/tauri.ts must all be flagged (zero Stage 2 exemptions)"
    );

    const prodMocks = await checkProdMocks(tmp);
    assert.equal(prodMocks.findings.length, 1, "only non-test MockRunner must be flagged");
    assert.ok(prodMocks.findings[0].message.includes("MockRunner"));

    const crateDeps = await checkCrateDependencies(tmp);
    assert.equal(crateDeps.status, "active");
    assert.equal(crateDeps.severity, "error");
    assert.equal(crateDeps.findings.length, 3, "store dep + reqwest dep + tokio::process::Command in core");

    const coreLayers = await checkCoreLayerDirection(tmp);
    assert.equal(coreLayers.status, "active");
    assert.equal(coreLayers.severity, "error");
    assert.equal(coreLayers.findings.length, 1, "tools -> run upward reference must be flagged");

    const ipcTypes = await checkHandwrittenIpcTypes(tmp);
    assert.equal(ipcTypes.severity, "error");
    assert.equal(ipcTypes.findings.length, 1, "src/types/ipc.ts must be flagged as blocking error");

    const featureIso = await checkFrontendFeatureIsolation(tmp);
    assert.equal(featureIso.status, "active");
    assert.equal(featureIso.severity, "error");
    assert.equal(featureIso.findings.length, 2);

    const swallow = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.ok(
      !swallow.findings.some((f) => f.file.endsWith("sample.rs") && f.line >= 7),
      "should ignore #[cfg(test)] module"
    );
    assert.ok(
      swallow.findings.some((f) => f.file.endsWith("bad.ts") && f.message.includes("empty catch")),
      "should flag empty catch"
    );

    const uiTerms = await checkUiInternalTerms(tmp);
    assert.ok(uiTerms.findings.length >= 5, "should flag HITL, Prism, harness, offload + i18n/en.ts Prism");

    // 9. Deprecated glossary terms in Rust/TS code (M12 #2)
    await mkdir(path.join(tmp, "src", "features", "legacy"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "features", "legacy", "badGlossary.ts"),
      [
        `import type { ScenarioPreset, OffloadedRef } from "@/core/bindings";`,
        `export const ch = "harness:phase";`,
        `export const ask = "hitl:approval_required";`,
      ].join("\n"),
    );
    const glossary = await checkGlossaryCodeTerms(tmp);
    assert.equal(glossary.severity, "error");
    assert.ok(
      glossary.findings.length >= 4,
      `expected >= 4 glossary code violations, got ${glossary.findings.length}`,
    );

    // 10. Unused / test-only public exports (Item 2.5 / M12 #5)
    await writeFile(
      path.join(tmp, "crates", "core", "src", "dead_export.rs"),
      [
        `pub fn dead_test_only_helper() -> usize { 42 }`,
        `#[cfg(test)]`,
        `mod tests { #[test] fn t() { assert_eq!(super::dead_test_only_helper(), 42); } }`,
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "src", "deadExports.ts"),
      [
        `export function deadHelper() { return 1; }`,
        `export const SINGLE_FILE_ONLY = 2;`,
        `export function realCaller() { return SINGLE_FILE_ONLY; }`,
      ].join("\n"),
    );
    // A multi-line `pub use` block re-exports but does not call: its continuation lines
    // must not count as production callers (CORE-07).
    await writeFile(
      path.join(tmp, "crates", "core", "src", "reexported.rs"),
      [
        `pub fn reexported_test_only_helper() -> usize { 7 }`,
        `pub fn reexported_and_called() -> usize { 8 }`,
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "crates", "core", "src", "reexports.rs"),
      [
        `pub use crate::reexported::{`,
        `    reexported_and_called,`,
        `    reexported_test_only_helper,`,
        `};`,
        `pub(crate) fn uses_reexport() -> usize { reexported_and_called() }`,
      ].join("\n"),
    );
    // A private import names an item without calling it either, single-line or multi-line (CORE-07b).
    await writeFile(
      path.join(tmp, "crates", "core", "src", "imported.rs"),
      [
        `pub fn imported_never_called() -> usize { 9 }`,
        `pub fn imported_in_block_never_called() -> usize { 10 }`,
        `pub fn imported_and_called() -> usize { 11 }`,
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "crates", "core", "src", "importer.rs"),
      [
        `use crate::imported::{imported_never_called, imported_and_called};`,
        `use crate::imported::{`,
        `    imported_in_block_never_called,`,
        `};`,
        `pub(crate) fn uses_import() -> usize { imported_and_called() }`,
      ].join("\n"),
    );
    const exportsReport = await checkTestOnlyPublicExports(tmp, stripRustTestModules);
    for (const name of ["imported_never_called", "imported_in_block_never_called"]) {
      assert.ok(
        exportsReport.findings.some((f) => f.message.includes(`'${name}'`)),
        `${name}: a name only imported by a private use statement has 0 production callers`,
      );
    }
    assert.ok(
      !exportsReport.findings.some((f) => f.message.includes("'imported_and_called'")),
      "an imported fn with a real production call after the use statement is not flagged",
    );
    assert.ok(
      exportsReport.findings.some((f) => f.message.includes("'reexported_test_only_helper'")),
      "a name listed only inside a multi-line pub use block has 0 production callers",
    );
    assert.ok(
      !exportsReport.findings.some((f) => f.message.includes("'reexported_and_called'")),
      "a re-exported fn with a real production call after the pub use block is not flagged",
    );
    assert.equal(exportsReport.severity, "error");
    assert.ok(
      exportsReport.findings.some((f) => f.message.includes("dead_test_only_helper")),
      "should flag Rust pub fn with 0 production callers",
    );
    assert.ok(
      exportsReport.findings.some((f) => f.message.includes("deadHelper")),
      "should flag TS export with 0 production callers",
    );
    assert.ok(
      exportsReport.findings.some((f) => f.message.includes("SINGLE_FILE_ONLY")),
      "should flag single-file-only TS export",
    );

    // 11. Test truthfulness: no reading .ts/.tsx/.rs source files in tests/ (Card 2.5 #1)
    await mkdir(path.join(tmp, "tests"), { recursive: true });
    await writeFile(
      path.join(tmp, "tests", "fake-source-check.test.mjs"),
      [
        `import { readFile } from "node:fs/promises";`,
        `import fs from "node:fs";`,
        `export async function bad() {`,
        `  const a = await readFile("src/app/TopNav.tsx", "utf8");`,
        `  const b = fs.readFileSync("crates/core/src/lib.rs", "utf8");`,
        `  const ok = await readFile("package.json", "utf8");`,
        `  return a + b + ok;`,
        `}`,
      ].join("\n"),
    );
    const truthReport = await checkTestTruthfulness(tmp, stripRustTestModules);
    assert.equal(truthReport.severity, "error");
    assert.equal(
      truthReport.findings.length,
      2,
      `expected exactly 2 source-reading findings (TSX + RS, ignoring package.json), got ${truthReport.findings.length}`,
    );

    const full = await runAllChecks(tmp);
    assert.equal(
      full.totalErrors,
      full.totalFindings,
      "all 8 Stage 3 checks are ENFORCED blocking errors",
    );
    assert.ok(full.totalErrors >= 19, "synthetic violations across all 8 groups must be blocking errors");
    assert.equal(full.totalWarnings, 0, "no warning-only checks remain in Stage 3");
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[GOV-044] check rule 11 rejects Rust test code that reads source text and allows data fixtures", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-rust-source-"));
  try {
    const coreSrc = path.join(tmp, "crates", "core", "src");
    await mkdir(path.join(coreSrc, "tests"), { recursive: true });
    await mkdir(path.join(tmp, "crates", "app", "tests"), { recursive: true });
    // The shape of the deleted a05 test: a unit test file that embeds production source.
    await writeFile(
      path.join(coreSrc, "tests", "unit.rs"),
      [
        `#[test]`,
        `fn no_mock_structs() {`,
        `    let src = include_str!("../run/runner.rs");`,
        `    assert!(!src.contains("struct Mock"));`,
        `    let prompt = include_str!("../prompt/templates/l1.md");`,
        `    assert!(!prompt.is_empty());`,
        `}`,
      ].join("\n"),
    );
    // Production includes of non-code templates and an inline #[cfg(test)] module.
    await writeFile(
      path.join(coreSrc, "lib.rs"),
      [
        `pub const ROLE: &str = include_str!("templates/role.md");`,
        `// include_str!("commented_out.rs") is not code`,
        `#[cfg(test)]`,
        `mod tests {`,
        `    #[test]`,
        `    fn reads_ui() {`,
        `        let ui = std::fs::read_to_string("src/app/App.tsx").unwrap();`,
        `        assert!(ui.contains("App"));`,
        `    }`,
        `}`,
      ].join("\n"),
    );
    // Integration tests: a crate-anchored path read through a binding (flagged), a temp-dir
    // file the test wrote (allowed) and a plugin .mjs located to run as a process (allowed).
    await writeFile(
      path.join(tmp, "crates", "app", "tests", "e2e.rs"),
      [
        `fn plugin_server() -> std::path::PathBuf {`,
        `    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/server.mjs")`,
        `}`,
        `#[test]`,
        `fn e2e() {`,
        `    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wiring.rs");`,
        `    let text = std::fs::read_to_string(&src).unwrap();`,
        `    let dir = tempfile::tempdir().unwrap();`,
        `    let written = std::fs::read_to_string(dir.path().join("src/main.rs")).unwrap();`,
        `    let fixture = std::fs::read_to_string(dir.path().join("data.json")).unwrap();`,
        `    let _ = std::process::Command::new("node").arg(plugin_server()).status();`,
        `    assert!(!text.is_empty() && !written.is_empty() && !fixture.is_empty());`,
        `}`,
      ].join("\n"),
    );

    const report = await checkTestTruthfulness(tmp, stripRustTestModules);
    assert.equal(report.severity, "error");
    const found = report.findings.map((f) => `${f.file}:${f.line}`).sort();
    assert.deepEqual(found, [
      "crates/app/tests/e2e.rs:7",
      "crates/core/src/lib.rs:7",
      "crates/core/src/tests/unit.rs:3",
    ]);
    const full = await runAllChecks(tmp);
    assert.equal(full.checks["test-truthfulness"].findings.length, 3, "the CLI path runs the Rust scan too");
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[GOV-020] check rejects console use in src/ outside the client log interface", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-console-"));
  try {
    await mkdir(path.join(tmp, "src", "features", "demo"), { recursive: true });
    await mkdir(path.join(tmp, "src", "core", "log"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "core", "log", "index.ts"),
      [
        `export function logWarn(m: string, err: unknown) {`,
        `  console.warn(m, err);`,
        `}`,
        `console.log("debug output stays forbidden here");`,
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "src", "features", "demo", "text.ts"),
      [
        "// console.warn in a comment is not a call",
        "/* console.error(x) */",
        `export const s = "console.warn('in a string')";`,
        "export const re = /console\\.(warn|error)/;",
        "export const sandbox = `<script>",
        "  console.error(err);",
        "</script>`;",
        `export const key = t("studio.console");`,
      ].join("\n"),
    );
    const swallowClean = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.deepEqual(
      swallowClean.findings.map((f) => `${f.file}:${f.line}`),
      ["src/core/log/index.ts:4"],
      "only console.log inside src/core/log is flagged; comments, strings, regexes and template text are not code",
    );

    await writeFile(
      path.join(tmp, "src", "features", "demo", "calls.ts"),
      [
        `export function f(err: unknown) {`,
        `  console.warn("[demo] failed:", err);`,
        "  return `${console.error(err)}`;",
        `}`,
        `export const c = console;`,
      ].join("\n"),
    );
    const swallow = await checkErrorSwallowingAndPlaceholders(tmp);
    const consoleFindings = swallow.findings.filter((f) => f.file === "src/features/demo/calls.ts");
    assert.deepEqual(consoleFindings.map((f) => f.line), [2, 3, 5]);
    assert.ok(consoleFindings.every((f) => f.message.includes("logWarn/logError")));

    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (err) => err.code === 1,
      "a reintroduced console call must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[GOV-023] check rejects one error code defined with two meanings across production files", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-codes-"));
  const write = async (rel, text) => {
    await mkdir(path.dirname(path.join(tmp, rel)), { recursive: true });
    await writeFile(path.join(tmp, rel), text);
  };
  try {
    await write(
      "crates/net/src/catalog.rs",
      [
        `fn status() -> AppError { AppError::coded("NET-011", ErrorClass::Transient, "directory returned HTTP 500") }`,
        `fn retry() -> AppError { AppError::coded("NET-011", ErrorClass::Transient, "directory returned HTTP 503") }`,
        `// "NET-900" in a comment is not a definition`,
        `#[cfg(test)]`,
        `mod tests {`,
        `    fn t() { assert_eq!(super::status().code(), "NET-012"); }`,
        `}`,
      ].join("\n"),
    );
    await write("crates/net/src/catalog_tests.rs", `fn t() { assert_eq!(code(), "APP-050"); }\n`);
    await write("crates/net/tests/catalog.rs", `fn t() { assert_eq!(code(), "NET-012"); }\n`);
    await write("crates/app/src/event_log.rs", `fn f() { tracing::warn!(code = "APP-050", "mutex poisoned"); }\n`);
    await write("crates/app/src/directory_view.rs", `fn f() { tracing::warn!(code = "NET-900", "unrelated"); }\n`);
    const clean = await checkErrorCodeMeanings(tmp, stripRustTestModules);
    assert.deepEqual(clean.findings, [], "one file per code, test modules, test files and comments are not collisions");
    await writeKernelPortFixture(tmp);
    // A whole tree has src/; rule 7 fails when it is missing.
    await mkdir(path.join(tmp, "src"), { recursive: true });
    await execFileAsync(process.execPath, [scriptPath], { cwd: tmp });

    await write(
      "crates/net/src/directory.rs",
      `fn absent() -> AppError { AppError::coded("NET-011", ErrorClass::UserFixable, "model absent") }\n`,
    );
    const collision = await checkErrorCodeMeanings(tmp, stripRustTestModules);
    assert.equal(collision.severity, "error");
    assert.deepEqual(
      collision.findings.map((f) => `${f.file}:${f.line}`),
      ["crates/net/src/catalog.rs:1", "crates/net/src/directory.rs:1"],
    );
    assert.ok(collision.findings.every((f) => f.message.includes("'NET-011'")));
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (err) => err.code === 1,
      "a reintroduced error code collision must fail pnpm check",
    );

    const shared = new Map([["NET-011", "one meaning raised in two files"]]);
    const allowed = await checkErrorCodeMeanings(tmp, stripRustTestModules, shared, new Map());
    assert.deepEqual(allowed.findings, [], "an allowlisted shared code is accepted");

    const pending = new Map([["APP-050", "split pending"]]);
    const stale = await checkErrorCodeMeanings(tmp, stripRustTestModules, shared, pending);
    assert.deepEqual(
      stale.findings.map((f) => f.message.match(/'([A-Z]+-\d+)'/)[1]),
      ["APP-050"],
      "a listed code left in a single production file is reported as stale",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[MOTION-01] check rule 14 rejects a reintroduced transition-all or an inlined copy of PRESS_TRANSITION and accepts explicit property lists", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-motion-"));
  try {
    await mkdir(path.join(tmp, "src", "features", "demo"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "features", "demo", "Clean.tsx"),
      [
        `// transition-all in a comment is not markup`,
        `import { PRESS_TRANSITION } from "@/ui/motion";`,
        `const a = cn(PRESS_TRANSITION, "duration-fast");`,
        `const b = "transition-opacity transition-transform transition-colors";`,
      ].join("\n"),
    );
    // The one definition of the shared press transition lives in src/ui.
    await mkdir(path.join(tmp, "src", "ui"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "ui", "motion.tsx"),
      `export const PRESS_TRANSITION =\n  "transition-[background-color,border-color,color,opacity,transform]";\n`,
    );
    await writeFile(path.join(tmp, "src", "clean.css"), ".x { transition: opacity var(--dur-fast); }\n");
    assert.deepEqual((await checkMotionTransitions(tmp)).findings, []);
    await writeKernelPortFixture(tmp);
    await execFileAsync(process.execPath, [scriptPath], { cwd: tmp });

    await writeFile(
      path.join(tmp, "src", "features", "demo", "Row.tsx"),
      `export const row = "rounded-lg border transition-all duration-fast";\n`,
    );
    await writeFile(path.join(tmp, "src", "bad.css"), ".y {\n  transition: all 120ms;\n}\n");
    await writeFile(
      path.join(tmp, "src", "features", "demo", "Chip.tsx"),
      `export const chip = "rounded-md transition-[background-color,border-color,color,opacity,transform] duration-fast";\n`,
    );
    const report = await checkMotionTransitions(tmp);
    assert.deepEqual(
      report.findings.map((f) => `${f.file}:${f.line}`).sort(),
      ["src/bad.css:2", "src/features/demo/Chip.tsx:1", "src/features/demo/Row.tsx:1"],
      "transition-all and a copy of the shared press transition outside src/ui are both rejected",
    );
    assert.match(
      report.findings.find((f) => f.file.endsWith("Chip.tsx")).message,
      /PRESS_TRANSITION/,
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (err) => err.code === 1 && /14\. No transition-all/.test(err.stdout),
      "a reintroduced transition-all must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[KERNEL-CAP-02] check rule 15 caps each crates/kernel/src file at 1,500 lines with no total limit, and kernel files are not double-counted by the 1,000-line rule", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-kernel-files-"));
  try {
    const kernelSrc = path.join(tmp, "crates", "kernel", "src");
    await mkdir(path.join(kernelSrc, "nested"), { recursive: true });
    await writeFile(path.join(kernelSrc, "lib.rs"), "pub const A: u8 = 1;\n".repeat(1500));
    await writeFile(path.join(kernelSrc, "types.rs"), "pub const B: u8 = 2;\n".repeat(1200));
    await writeFile(path.join(kernelSrc, "nested", "more.rs"), "pub const C: u8 = 3;\n".repeat(900));

    await writeKernelPortFixture(tmp);
    // A whole tree has src/; rule 7 fails when it is missing.
    await mkdir(path.join(tmp, "src"), { recursive: true });

    // (a) 3,600 lines in total, every file <= 1,500: no kernel finding, no 1,000-line finding.
    const within = await runAllChecks(tmp);
    assert.equal(within.checks["kernel-file-size"].severity, "error");
    assert.deepEqual(within.checks["kernel-file-size"].findings, []);
    assert.deepEqual(
      within.checks["file-size"].findings.filter((f) => f.file.startsWith("crates/kernel/src/")),
      [],
      "kernel files are governed by rule 15 only",
    );
    assert.equal(within.totalErrors, 0);
    await execFileAsync(process.execPath, [scriptPath], { cwd: tmp });

    // (b) one nested kernel file at 1,501 lines is blocked, naming the file and the limit.
    await writeFile(path.join(kernelSrc, "nested", "more.rs"), "pub const C: u8 = 3;\n".repeat(1501));
    const over = await runAllChecks(tmp);
    const findings = over.checks["kernel-file-size"].findings;
    assert.equal(findings.length, 1);
    assert.equal(findings[0].rule, "kernel-file-size");
    assert.equal(findings[0].file, "crates/kernel/src/nested/more.rs");
    assert.match(findings[0].message, /1501 lines \(limit 1500/);
    assert.deepEqual(
      over.checks["file-size"].findings.filter((f) => f.file.startsWith("crates/kernel/src/")),
      [],
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (error) => error.code === 1 && /crates\/kernel\/src\/nested\/more\.rs:1501 .*limit 1500/.test(error.stdout),
    );

    // (c) a non-kernel production file at 1,001 lines is still blocked by the 1,000-line rule.
    await writeFile(path.join(kernelSrc, "nested", "more.rs"), "pub const C: u8 = 3;\n".repeat(900));
    await mkdir(path.join(tmp, "crates", "core", "src"), { recursive: true });
    await writeFile(path.join(tmp, "crates", "core", "src", "big.rs"), "pub const D: u8 = 4;\n".repeat(1001));
    const nonKernel = await runAllChecks(tmp);
    assert.deepEqual(nonKernel.checks["kernel-file-size"].findings, []);
    assert.deepEqual(
      nonKernel.checks["file-size"].findings.map((f) => f.file),
      ["crates/core/src/big.rs"],
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (error) => error.code === 1 && /crates\/core\/src\/big\.rs/.test(error.stdout),
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[FE-STATE-03] check rejects a promise .catch callback that only yields a literal anywhere in src/", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-catch-literal-"));
  try {
    await mkdir(path.join(tmp, "src", "app"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "app", "bootstrap.ts"),
      [
        `export async function boot(ipc: any, logWarn: any, setError: any) {`,
        `  const asks = await ipc.listPendingAsks().catch(() => [] as AskRequest[]);`,
        `  const spaces = await ipc.listBrowserSpaces().catch((err: unknown) => null);`,
        `  const profile = await ipc.getProfile().catch(() => ({}));`,
        `  await ipc.ping().catch(() => {`,
        `    return false;`,
        `  });`,
        `  await ipc.count().catch(function () { return 0; });`,
        `  await ipc.name().catch(async (e) => '');`,
        `  await ipc.load().catch((err) => { logWarn("app", "load_failed", err); setError(err); });`,
        `  await ipc.load().catch((err) => setError(err));`,
        `  // a comment about .catch(() => []) is not code`,
        `  const doc = "x.catch(() => null)";`,
        `  return [asks, spaces, profile, doc];`,
        `}`,
      ].join("\n"),
    );
    const swallow = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.deepEqual(
      swallow.findings.filter((f) => f.message.includes("only yields a literal")).map((f) => `${f.file}:${f.line}`),
      ["src/app/bootstrap.ts:2", "src/app/bootstrap.ts:3", "src/app/bootstrap.ts:4", "src/app/bootstrap.ts:5",
        "src/app/bootstrap.ts:8", "src/app/bootstrap.ts:9"],
      "every callback that turns a rejection into a literal is flagged; logging handlers, comments and strings are not",
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (err) => err.code === 1,
      "a reintroduced literal .catch must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[PALACE-KEY-01] crate-deps lets only the single secret store and the palace key store build secret files (ADR-017)", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-secret-files-"));
  try {
    const call = 'fn key() { let _s = SecretStore::for_file_backend(dir.join(".k")); }\n';
    await writeCargoWorkspace(tmp, { store: "", app: "" });
    for (const crate of ["store", "app"]) {
      await mkdir(path.join(tmp, "crates", crate, "src", "memory"), { recursive: true });
    }
    await writeFile(path.join(tmp, "crates", "store", "src", "secrets.rs"), `pub ${call}`);
    await writeFile(path.join(tmp, "crates", "store", "src", "memory", "embedded.rs"), call);
    await writeFile(
      path.join(tmp, "crates", "store", "src", "lib.rs"),
      `// for_file_backend( in a comment is fine\n#[cfg(test)]\nmod tests {\n    ${call}}\n`,
    );
    const allowed = await checkCrateDependencies(tmp);
    assert.deepEqual(allowed.findings, [], "the two approved writers, comments and test modules pass");

    await writeFile(path.join(tmp, "crates", "store", "src", "settings.rs"), call);
    await writeFile(path.join(tmp, "crates", "app", "src", "memory", "router.rs"), `\n${call}`);
    const blocked = await checkCrateDependencies(tmp);
    assert.deepEqual(
      blocked.findings.map((f) => `${f.file}:${f.line}`).sort(),
      ["crates/app/src/memory/router.rs:2", "crates/store/src/settings.rs:1"],
    );
    for (const finding of blocked.findings) {
      assert.equal(finding.rule, "crate-deps");
      assert.match(
        finding.message,
        /secret files may only be written by crates\/store\/src\/secrets\.rs and crates\/store\/src\/memory\/embedded\.rs \(ADR-017\)/,
      );
    }
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (error) => error.code === 1 && /crates\/store\/src\/settings\.rs:1 .*ADR-017/.test(error.stdout),
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[LINT-FMT-01] check rule 17 runs cargo fmt --check on a real cargo project, names unformatted files, and fails when cargo cannot run", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-rustfmt-"));
  const noTools = await mkdtemp(path.join(os.tmpdir(), "noexp-check-rustfmt-path-"));
  try {
    await mkdir(path.join(tmp, "src"), { recursive: true });
    await writeFile(
      path.join(tmp, "Cargo.toml"),
      '[package]\nname = "fmt_fixture"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n',
    );
    const libPath = path.join(tmp, "src", "lib.rs");

    // (a) formatted source: no finding, CLI exits 0.
    await writeKernelPortFixture(tmp);
    await writeFile(libPath, "pub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n");
    const clean = await runAllChecks(tmp);
    assert.equal(clean.checks.rustfmt.severity, "error");
    assert.deepEqual(clean.checks.rustfmt.findings, []);
    await execFileAsync(process.execPath, [scriptPath], { cwd: tmp });

    // (b) several statements packed on one line: blocked, naming the file.
    await writeFile(libPath, "pub fn add(a: u8, b: u8) -> u8 { let c = a; let d = b; c + d }\n");
    const packed = await runAllChecks(tmp);
    assert.deepEqual(
      packed.checks.rustfmt.findings.map((f) => [f.rule, f.file]),
      [["rustfmt", "src/lib.rs"]],
    );
    assert.match(packed.checks.rustfmt.findings[0].message, /cargo fmt --all/);
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (error) => error.code === 1 && /src\/lib\.rs:1 +not formatted with rustfmt/.test(error.stdout),
    );

    // (c) cargo not on PATH: the gate fails loudly instead of passing unchecked.
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp, env: { ...process.env, PATH: noTools } }),
      (error) => error.code === 1 && /cargo fmt could not run: `cargo` was not found on PATH/.test(error.stdout),
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
    await rm(noTools, { recursive: true, force: true });
  }
});

test("[CRATE-05] crate-deps reads the real cargo metadata: target, dev and build sections, renamed packages and the full capability table are checked, and the gate fails when cargo cannot read the manifests", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-cargo-metadata-"));
  const noTools = await mkdtemp(path.join(os.tmpdir(), "noexp-check-cargo-metadata-path-"));
  // The current policy on a workspace shaped like this repository: no findings.
  const workspace = {
    kernel: "",
    store: `\n[dependencies]\nkernel = { path = "../kernel" }\nrusqlite = "0.32"\n`,
    net: `\n[dependencies]\nkernel = { path = "../kernel" }\nreqwest = "0.12"\nupdater-http = { package = "reqwest", version = "0.13", optional = true }\ntokio-tungstenite = "0.30"\n`,
    drivers: `\n[dependencies]\nkernel = { path = "../kernel" }\n\n[target.'cfg(unix)'.dependencies]\nrustix = "1"\n`,
    core: `\n[dependencies]\nkernel = { path = "../kernel" }\n\n[dev-dependencies]\ndrivers = { path = "../drivers" }\nnet = { path = "../net" }\nstore = { path = "../store" }\n`,
    app: `\n[dependencies]\nkernel = { path = "../kernel" }\nstore = { path = "../store" }\nnet = { path = "../net" }\ndrivers = { path = "../drivers" }\ncore = { path = "../core" }\n\n[dev-dependencies]\nrusqlite = "0.32"\n`,
    desktop: `\n[build-dependencies]\ntauri-build = "2"\n\n[dependencies]\napp = { path = "../app" }\nkernel = { path = "../kernel" }\ntauri = "2"\ntauri-plugin-updater = "2"\n`,
    server: `\n[dependencies]\napp = { path = "../app" }\nkernel = { path = "../kernel" }\naxum = "0.8"\n\n[dev-dependencies]\nnoexp_core = { package = "core", path = "../core" }\nstore = { path = "../store" }\n`,
  };
  const variant = async (name, overrides) => {
    const root = path.join(tmp, name);
    await mkdir(root);
    await writeCargoWorkspace(root, { ...workspace, ...overrides });
    // Like this repository, drivers has its process boundary module (INFRA-06).
    await writeFile(path.join(root, "crates", "drivers", "src", "process.rs"), "");
    const result = await checkCrateDependencies(root);
    assert.equal(result.severity, "error");
    return result.findings.map((f) => `${f.file}:${f.line} ${f.message}`);
  };
  try {
    assert.deepEqual(await variant("clean", {}), []);

    // Each case below passed the old `[dependencies]`-only parser unseen.
    const cases = [
      [
        "target-section",
        { core: `${workspace.core}\n[target.'cfg(unix)'.dependencies]\nstore = { path = "../store" }\n` },
        [/^crates\/core\/Cargo\.toml:15 crate 'core' is not allowed to depend on internal crate 'store' in \[target\.'cfg\(unix\)'\.dependencies\]$/],
      ],
      [
        "dev-section",
        { drivers: `${workspace.drivers}\n[dev-dependencies]\nstore = { path = "../store" }\n` },
        [/^crates\/drivers\/Cargo\.toml:13 crate 'drivers' is not allowed to depend on internal crate 'store' in \[dev-dependencies\]$/],
      ],
      [
        "dev-capability",
        { core: `${workspace.core}rusqlite = "0.32"\n` },
        [/^crates\/core\/Cargo\.toml:13 capability 'database' \('rusqlite', \[dev-dependencies\]\) is only allowed in \[store\], found in 'core'$/],
      ],
      [
        "build-section",
        { core: `${workspace.core}\n[build-dependencies]\nreqwest = "0.12"\n` },
        [/^crates\/core\/Cargo\.toml:15 capability 'network' \('reqwest', \[build-dependencies\]\) is only allowed in \[net, server\], found in 'core'$/],
      ],
      [
        "renamed-packages",
        {
          core: `\n[dependencies]\nkernel = { path = "../kernel" }\nhttp = { package = "reqwest", version = "0.12" }\nlocal_store = { package = "store", path = "../store" }\n`,
        },
        [
          /^crates\/core\/Cargo\.toml:8 capability 'network' \('reqwest' \(as 'http'\), \[dependencies\]\) is only allowed in \[net, server\], found in 'core'$/,
          /^crates\/core\/Cargo\.toml:9 crate 'core' is not allowed to depend on internal crate 'store' \(as 'local_store'\) in \[dependencies\]$/,
        ],
      ],
      [
        "websocket-capability",
        { drivers: `${workspace.drivers}tokio-tungstenite = "0.30"\n` },
        [/^crates\/drivers\/Cargo\.toml:11 capability 'network' \('tokio-tungstenite', \[target\.'cfg\(unix\)'\.dependencies\]\) is only allowed in \[net, server\], found in 'drivers'$/],
      ],
      [
        "tauri-plugin-capability",
        { app: `${workspace.app}tauri-plugin-updater = "2"\n` },
        [/^crates\/app\/Cargo\.toml:15 capability 'tauri-shell' \('tauri-plugin-updater', \[dev-dependencies\]\) is only allowed in \[desktop\], found in 'app'$/],
      ],
      [
        "unregistered-member",
        { extra: `\n[dependencies]\nkernel = { path = "../kernel" }\n` },
        [/^crates\/extra\/Cargo\.toml:1 workspace crate 'extra' is not in the crate dependency allowlist/],
      ],
    ];
    for (const [name, overrides, expected] of cases) {
      const findings = await variant(name, overrides);
      assert.equal(findings.length, expected.length, `${name}: ${JSON.stringify(findings)}`);
      expected.forEach((re, i) => assert.match(findings[i], re, name));
    }

    // Crate manifests without a workspace root: cargo cannot read them, so the gate fails.
    const noRoot = path.join(tmp, "no-root");
    await mkdir(path.join(noRoot, "crates", "core", "src"), { recursive: true });
    await writeFile(
      path.join(noRoot, "crates", "core", "Cargo.toml"),
      `[package]\nname = "core"\n\n[dependencies]\nreqwest = "0.12"\n`,
    );
    const noRootFindings = (await checkCrateDependencies(noRoot)).findings;
    assert.equal(noRootFindings.length, 1);
    assert.match(
      noRootFindings[0].message,
      /^cargo metadata could not read the crate manifests: the repository root has no workspace Cargo\.toml\./,
    );

    // cargo not on PATH: the CLI exits 1 and says why instead of passing unchecked.
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], {
        cwd: path.join(tmp, "clean"),
        env: { ...process.env, PATH: noTools },
      }),
      (error) =>
        error.code === 1 &&
        /Cargo\.toml:0 +cargo metadata could not read the crate manifests: `cargo` was not found on PATH/.test(error.stdout),
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
    await rm(noTools, { recursive: true, force: true });
  }
});
