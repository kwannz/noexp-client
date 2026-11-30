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
  checkUiInternalTerms,
  runAllChecks,
} from "../scripts/check.mjs";

const execFileAsync = promisify(execFile);

test("pnpm check CLI runs in Stage 0 warning mode (exits 0 and reports current violations)", async () => {
  const { stdout } = await execFileAsync(process.execPath, ["scripts/check.mjs", "--json"], {
    cwd: path.resolve("."),
  });
  const report = JSON.parse(stdout);
  assert.equal(report.mode, "warn");
  assert.ok(report.checks["file-size"].findings.length > 0, "should detect >1000-line files");
  assert.equal(report.checks["crate-deps"].status, "reserved");
  assert.equal(report.checks["feature-isolation"].status, "reserved");
  assert.ok(
    report.checks["swallow-or-placeholder"].findings.length > 0,
    "should detect current error swallowing / mock structs"
  );
  assert.ok(
    report.checks["ui-internal-terms"].findings.length > 0,
    "should detect current UI internal terms (Prism / HITL / etc.)"
  );
});

test("check scanners accurately detect synthetic violations across all 5 rule groups", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-test-"));
  try {
    // 1. File size > 1000 lines
    await mkdir(path.join(tmp, "src"), { recursive: true });
    await writeFile(path.join(tmp, "src", "huge.ts"), "export const x = 1;\n".repeat(1005));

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

    // 4. Error swallowing, placeholder, mock in prod, debug output (ignoring #[cfg(test)])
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
        "  fn ok_in_tests() { let _ = 1; println!(\"ok\"); }",
        "}",
      ].join("\n")
    );
    await writeFile(
      path.join(tmp, "src", "bad.ts"),
      "try { x(); } catch (e) {}\nconsole.log('hi');\n"
    );

    // 5. UI internal terms
    await mkdir(path.join(tmp, "src", "components"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "components", "Panel.tsx"),
      `export const Panel = () => <button title="Test HITL">Prism harness offload</button>;\n`
    );

    const fileSize = await checkFileLineLimits(tmp);
    assert.equal(fileSize.findings.length, 1);

    const crateDeps = await checkCrateDependencies(tmp);
    assert.equal(crateDeps.status, "active");
    assert.equal(crateDeps.findings.length, 2);

    const featureIso = await checkFrontendFeatureIsolation(tmp);
    assert.equal(featureIso.status, "active");
    assert.equal(featureIso.findings.length, 2);

    const swallow = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.ok(
      swallow.findings.some((f) => f.file.endsWith("sample.rs") && f.message.includes("mock")),
      "should flag MockRunner"
    );
    assert.ok(
      !swallow.findings.some((f) => f.file.endsWith("sample.rs") && f.line >= 7),
      "should ignore #[cfg(test)] module"
    );
    assert.ok(
      swallow.findings.some((f) => f.file.endsWith("bad.ts") && f.message.includes("empty catch")),
      "should flag empty catch"
    );

    const uiTerms = await checkUiInternalTerms(tmp);
    assert.ok(uiTerms.findings.length >= 4, "should flag HITL, Prism, harness, offload");

    const full = await runAllChecks(tmp);
    assert.ok(full.totalFindings >= 12);
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
