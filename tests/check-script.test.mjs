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
  runAllChecks,
} from "../scripts/check.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");

test("pnpm check CLI enforces Stage 2 gates and passes cleanly on current repository", async () => {
  const { stdout } = await execFileAsync(process.execPath, [scriptPath, "--json"], {
    cwd: path.resolve("."),
  });
  const report = JSON.parse(stdout);
  assert.equal(report.stage, 2);
  assert.equal(report.mode, "stage2-enforced");
  assert.equal(report.totalErrors, 0, "current repository must have zero Stage 2 blocking errors");
  assert.equal(report.checks["file-size"].severity, "error");
  assert.equal(report.checks["file-size"].findings.length, 0, "no files >1000 lines (zero exemptions)");
  assert.equal(report.checks["prod-mocks"].severity, "error");
  assert.equal(report.checks["prod-mocks"].findings.length, 0, "no production Mock* structs");
  assert.equal(report.checks["crate-deps"].status, "active");
  assert.equal(report.checks["crate-deps"].severity, "error");
  assert.equal(report.checks["crate-deps"].findings.length, 0, "all 8 crates must obey Rules 1 & 2");
  assert.equal(report.checks["core-layers"].status, "active");
  assert.equal(report.checks["core-layers"].severity, "error");
  assert.equal(report.checks["core-layers"].findings.length, 0, "crates/core must obey Rule 3 downward-only calls");
  assert.equal(report.checks["handwritten-ipc-types"].status, "active");
  assert.equal(report.checks["handwritten-ipc-types"].severity, "error");
  assert.equal(report.checks["handwritten-ipc-types"].findings.length, 0, "legacy src/types/ipc.ts must not exist");
  assert.equal(report.checks["feature-isolation"].status, "active");
  assert.equal(report.checks["feature-isolation"].severity, "error");
  assert.equal(report.checks["feature-isolation"].findings.length, 0, "src/features/ must have zero sibling cross-imports");
  assert.ok(
    report.checks["swallow-or-placeholder"].findings.length > 0,
    "should continue tracking Stage 3 error-swallowing warnings"
  );
  assert.ok(
    report.checks["ui-internal-terms"].findings.length > 0,
    "should continue tracking Stage 3 Prism UI term warnings"
  );
});

test("pnpm check CLI blocks (exit code 1) on Stage 1/2 enforced gates without --strict", async () => {
  const tmpFileSize = await mkdtemp(path.join(os.tmpdir(), "noexp-check-size-"));
  const tmpMock = await mkdtemp(path.join(os.tmpdir(), "noexp-check-mock-"));
  const tmpProc = await mkdtemp(path.join(os.tmpdir(), "noexp-check-proc-"));
  const tmpCoreLayer = await mkdtemp(path.join(os.tmpdir(), "noexp-check-layer-"));
  const tmpIpc = await mkdtemp(path.join(os.tmpdir(), "noexp-check-ipc-"));
  const tmpFeature = await mkdtemp(path.join(os.tmpdir(), "noexp-check-feature-"));
  const tmpWarnOnly = await mkdtemp(path.join(os.tmpdir(), "noexp-check-warn-"));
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

    // 5. Stage 3 warning-only violation exits 0 by default, exits 1 under --strict
    await mkdir(path.join(tmpWarnOnly, "crates", "app", "src"), { recursive: true });
    await writeFile(
      path.join(tmpWarnOnly, "crates", "app", "src", "warn.rs"),
      "pub fn f() { let _ = 1; }\n"
    );
    const { stdout } = await execFileAsync(process.execPath, [scriptPath, "--json"], {
      cwd: tmpWarnOnly,
    });
    const warnReport = JSON.parse(stdout);
    assert.equal(warnReport.totalErrors, 0);
    assert.equal(warnReport.totalWarnings, 1);

    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath, "--strict"], { cwd: tmpWarnOnly }),
      (err) => err.code === 1,
      "warning-only violation must fail under --strict"
    );
  } finally {
    await rm(tmpFileSize, { recursive: true, force: true });
    await rm(tmpMock, { recursive: true, force: true });
    await rm(tmpProc, { recursive: true, force: true });
    await rm(tmpCoreLayer, { recursive: true, force: true });
    await rm(tmpIpc, { recursive: true, force: true });
    await rm(tmpFeature, { recursive: true, force: true });
    await rm(tmpWarnOnly, { recursive: true, force: true });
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
    await writeFile(
      path.join(tmp, "crates", "core", "Cargo.toml"),
      `[package]\nname = "core"\n\n[dependencies]\nkernel = { path = "../kernel" }\nstore = { path = "../store" }\nreqwest = "0.12"\n`
    );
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
      path.join(tmp, "crates", "drivers", "Cargo.toml"),
      `[package]\nname = "drivers"\n\n[dependencies]\nkernel = { path = "../kernel" }\n`
    );
    await writeFile(
      path.join(tmp, "crates", "drivers", "src", "ok.rs"),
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
      `export const en = {\n  "hitl.key": "Prism Studio",\n};\n`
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

    const full = await runAllChecks(tmp);
    assert.equal(
      full.totalErrors,
      11,
      "3 oversized files + 1 prod mock + 3 crate-deps + 1 core-layers + 1 handwritten-ipc-types + 2 feature-isolation = 11 blocking errors"
    );
    assert.ok(full.totalWarnings >= 8);
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
