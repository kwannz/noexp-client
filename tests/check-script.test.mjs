import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import {
  checkCrateDependencies,
  checkErrorSwallowingAndPlaceholders,
  checkFileLineLimits,
  checkFrontendFeatureIsolation,
  checkProdMocks,
  checkUiInternalTerms,
  runAllChecks,
} from "../scripts/check.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");

test("pnpm check CLI enforces Stage 1 gates and passes cleanly on current repository", async () => {
  const { stdout } = await execFileAsync(process.execPath, [scriptPath, "--json"], {
    cwd: path.resolve("."),
  });
  const report = JSON.parse(stdout);
  assert.equal(report.stage, 1);
  assert.equal(report.mode, "stage1-enforced");
  assert.equal(report.totalErrors, 0, "current repository must have zero Stage 1 blocking errors");
  assert.equal(report.checks["file-size"].severity, "error");
  assert.equal(report.checks["file-size"].findings.length, 0, "no non-exempt files >1000 lines");
  assert.equal(report.checks["prod-mocks"].severity, "error");
  assert.equal(report.checks["prod-mocks"].findings.length, 0, "no production Mock* structs");
  assert.equal(report.checks["crate-deps"].status, "active");
  assert.equal(report.checks["crate-deps"].findings.length, 0, "all 8 crates must obey dependency allowlist");
  assert.equal(report.checks["feature-isolation"].status, "reserved");
  assert.ok(
    report.checks["swallow-or-placeholder"].findings.length > 0,
    "should continue tracking Stage 3 error-swallowing warnings"
  );
  assert.ok(
    report.checks["ui-internal-terms"].findings.length > 0,
    "should continue tracking Stage 3 Prism UI term warnings"
  );
});

test("pnpm check CLI blocks (exit code 1) on >1000-line files or prod Mock* without --strict", async () => {
  const tmpFileSize = await mkdtemp(path.join(os.tmpdir(), "noexp-check-size-"));
  const tmpMock = await mkdtemp(path.join(os.tmpdir(), "noexp-check-mock-"));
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
    await mkdir(path.join(tmpMock, "src-tauri", "src"), { recursive: true });
    await writeFile(
      path.join(tmpMock, "src-tauri", "src", "driver.rs"),
      "pub struct MockLeak;\n"
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmpMock }),
      (err) => err.code === 1,
      "production Mock* struct must exit 1 without --strict"
    );

    // 3. Stage 3 warning-only violation exits 0 by default, exits 1 under --strict
    await mkdir(path.join(tmpWarnOnly, "src-tauri", "src"), { recursive: true });
    await writeFile(
      path.join(tmpWarnOnly, "src-tauri", "src", "warn.rs"),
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
    await rm(tmpWarnOnly, { recursive: true, force: true });
  }
});

test("check scanners accurately detect synthetic violations across all 6 rule groups", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-test-"));
  try {
    // 1. File size > 1000 lines (including src-tauri/tests and temporary exemption check)
    await mkdir(path.join(tmp, "src", "lib"), { recursive: true });
    await mkdir(path.join(tmp, "src-tauri", "tests"), { recursive: true });
    await writeFile(path.join(tmp, "src", "huge.ts"), "export const x = 1;\n".repeat(1005));
    await writeFile(path.join(tmp, "src-tauri", "tests", "huge_test.rs"), "// line\n".repeat(1005));
    await writeFile(path.join(tmp, "src", "lib", "tauri.ts"), "// exempt\n".repeat(1005));

    // 2. Crate dependency allowlist violation (core depending on store & reqwest)
    await mkdir(path.join(tmp, "crates", "core"), { recursive: true });
    await writeFile(
      path.join(tmp, "crates", "core", "Cargo.toml"),
      `[package]\nname = "core"\n\n[dependencies]\nkernel = { path = "../kernel" }\nstore = { path = "../store" }\nreqwest = "0.12"\n`
    );

    // 3. Frontend features/ cross-import violation
    await mkdir(path.join(tmp, "src", "features", "chat"), { recursive: true });
    await mkdir(path.join(tmp, "src", "features", "sidebar"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "features", "chat", "index.ts"),
      `import { Sidebar } from "../sidebar/Sidebar";\nimport { foo } from "@/features/models/store";\n`
    );

    // 4 & 5. Production Mock*, error swallowing, placeholder, debug output (ignoring #[cfg(test)])
    await mkdir(path.join(tmp, "src-tauri", "src"), { recursive: true });
    await writeFile(
      path.join(tmp, "src-tauri", "src", "sample.rs"),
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
    assert.equal(fileSize.findings.length, 2, "huge.ts and src-tauri/tests/huge_test.rs must be flagged");
    assert.equal(fileSize.exempted.length, 1, "src/lib/tauri.ts should be listed as temporary Stage 2 exemption");

    const prodMocks = await checkProdMocks(tmp);
    assert.equal(prodMocks.findings.length, 1, "only non-test MockRunner must be flagged");
    assert.ok(prodMocks.findings[0].message.includes("MockRunner"));

    const crateDeps = await checkCrateDependencies(tmp);
    assert.equal(crateDeps.status, "active");
    assert.equal(crateDeps.findings.length, 2);

    const featureIso = await checkFrontendFeatureIsolation(tmp);
    assert.equal(featureIso.status, "active");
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
    assert.equal(full.totalErrors, 3, "2 oversized files + 1 prod mock = 3 blocking errors");
    assert.ok(full.totalWarnings >= 10);
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
