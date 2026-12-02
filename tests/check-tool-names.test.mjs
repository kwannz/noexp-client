import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { checkToolNameLiterals } from "../scripts/check-tool-names.mjs";
import { stripRustTestModules } from "../scripts/check.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");

test("[CORE-02] built-in tool-name literals appear only in the tool registry", async () => {
  const result = await checkToolNameLiterals(path.resolve("."), stripRustTestModules);
  assert.equal(result.status, "active");
  assert.equal(result.severity, "error");
  assert.deepEqual(
    result.findings.map((f) => `${f.file}:${f.line} ${f.message}`),
    [],
    "production Rust names tools through the registry",
  );
  assert.deepEqual(
    [...new Set(result.exempted.map((f) => f.file))],
    ["crates/store/src/builtin_skills.rs"],
    "only the store crate's seed skills are exempt",
  );
});

test("[CORE-02] check rule 19 rejects a tool-name literal outside the registry and fails pnpm check", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-tool-names-"));
  try {
    await mkdir(path.join(tmp, "crates", "core", "src", "tools"), { recursive: true });
    await mkdir(path.join(tmp, "crates", "core", "src", "run"), { recursive: true });
    await writeFile(
      path.join(tmp, "crates", "core", "src", "tools", "registry.rs"),
      [
        `pub const DELEGATE_TOOL_NAME: &str = "delegate";`,
        `pub(crate) const SSH_EXEC_TOOL_NAME: &str = "ssh_exec";`,
        `fn spec() -> &'static str { "ssh_exec" }`,
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "crates", "core", "src", "run", "tool_batch.rs"),
      [
        `// a comment naming "delegate" is not code`,
        `fn refuse(name: &str) -> bool {`,
        `    name == "delegate" || name == "request_capability"`,
        `}`,
        `fn lock(name: &str) -> bool { matches!(name, "ssh_exec") } // "delegate"`,
        `fn message() -> &'static str { "Unknown tool: ssh_exec, delegate" }`,
        `#[cfg(test)]`,
        `mod tests {`,
        `    const CALL: &str = "ssh_exec";`,
        `}`,
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "crates", "core", "src", "run", "tests_batch.rs"),
      `const CALL: &str = "delegate";\n`,
    );
    const result = await checkToolNameLiterals(tmp, stripRustTestModules);
    assert.deepEqual(
      result.findings.map((f) => `${f.rule} ${f.file}:${f.line}`),
      [
        "tool-name-literals crates/core/src/run/tool_batch.rs:3",
        "tool-name-literals crates/core/src/run/tool_batch.rs:5",
      ],
      "literals in code are flagged; the registry, comments, longer strings, names the registry does not own and test code are not",
    );
    assert.match(result.findings[0].message, /"delegate"/);
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath, "--json"], { cwd: tmp }),
      (err) =>
        err.code === 1 && JSON.parse(err.stdout).checks["tool-name-literals"].findings.length === 2,
      "a tool-name literal outside the registry must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[CORE-02] check rule 19 fails when the tool registry is missing from crates/core", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-tool-names-"));
  try {
    const before = await checkToolNameLiterals(tmp, stripRustTestModules);
    assert.equal(before.status, "reserved", "a tree without crates/core is not checked");
    await mkdir(path.join(tmp, "crates", "core", "src"), { recursive: true });
    const result = await checkToolNameLiterals(tmp, stripRustTestModules);
    assert.deepEqual(
      result.findings.map((f) => `${f.file}:${f.line}`),
      ["crates/core/src/tools/registry.rs:1"],
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
