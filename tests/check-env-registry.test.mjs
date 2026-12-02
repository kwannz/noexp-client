import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { checkEnvRegistry } from "../scripts/check-env-registry.mjs";
import { stripRustTestModules } from "../scripts/check.mjs";

const execFileAsync = promisify(execFile);
const checkScript = path.resolve("scripts/check.mjs");
const envScript = path.resolve("scripts/check-env-registry.mjs");

const REGISTRY = [
  "pub struct FlagVar;",
  "pub const TEST_MODE: FlagVar = FlagVar {",
  '    name: "NOEXP_TEST_MODE",',
  "    default: false,",
  "    doc:",
  '        "Marks a test run, with a description long enough for rustfmt to move it.",',
  "};",
  "",
  "pub const LOG_MAX_BYTES: CountVar = CountVar {",
  '    name: "NOEXP_LOG_MAX_BYTES",',
  "    default: 209_715_200,",
  "    min: 1,",
  "    max: u64::MAX,",
  '    doc: "Log directory cap.",',
  "};",
  "",
].join("\n");

async function fixture(files) {
  const root = await mkdtemp(path.join(os.tmpdir(), "noexp-check-env-registry-"));
  for (const [rel, content] of Object.entries(files)) {
    await mkdir(path.dirname(path.join(root, rel)), { recursive: true });
    await writeFile(path.join(root, rel), content);
  }
  return root;
}

const README = "# x\n\n<!-- env-registry:start -->\n<!-- env-registry:end -->\n";

test("[XC-10] the repository reads NOEXP_* only through the kernel registry and the README table matches it", async () => {
  const result = await checkEnvRegistry(path.resolve("."), stripRustTestModules);
  assert.equal(result.status, "active");
  assert.equal(result.severity, "error");
  assert.deepEqual(result.findings, []);
});

test("[XC-10] rule 19 rejects a NOEXP_ literal in production Rust and a stale README table, and fails pnpm check", async () => {
  const root = await fixture({
    "crates/kernel/src/env.rs": REGISTRY,
    "crates/app/src/logging.rs": [
      "fn days() -> Option<String> {",
      '    std::env::var("NOEXP_LOG_RETENTION_DAYS").ok()',
      "}",
      "#[cfg(test)]",
      "mod tests {",
      '    const X: &str = "NOEXP_IN_A_TEST_MODULE";',
      "}",
      "",
    ].join("\n"),
    "crates/app/src/logging/tests.rs": 'const X: &str = "NOEXP_IN_TESTS_RS";\n',
    "crates/app/tests/logging.rs": 'const X: &str = "NOEXP_IN_AN_INTEGRATION_TEST";\n',
    "README.md": README.replace("start -->\n", "start -->\n| stale |\n"),
  });
  try {
    const result = await checkEnvRegistry(root, stripRustTestModules);
    assert.deepEqual(
      result.findings.map((f) => `${f.file}:${f.line}`),
      ["crates/app/src/logging.rs:2", "README.md:3"],
      JSON.stringify(result.findings, null, 2),
    );
    await assert.rejects(
      execFileAsync(process.execPath, [checkScript, "--json"], { cwd: root, maxBuffer: 32 * 1024 * 1024 }),
      (err) => {
        const report = JSON.parse(err.stdout);
        assert.equal(report.checks["env-registry"].findings.length, 2);
        return true;
      },
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("[XC-10] --write regenerates the README table from the registry, after which the rule passes", async () => {
  const root = await fixture({ "crates/kernel/src/env.rs": REGISTRY, "README.md": README });
  try {
    await execFileAsync(process.execPath, [envScript, "--write"], { cwd: root });
    const readme = await readFile(path.join(root, "README.md"), "utf8");
    assert.match(
      readme,
      /\| `NOEXP_TEST_MODE` \| `1`\/`true` or `0`\/`false` \| off \| Marks a test run, with a description long enough for rustfmt to move it\. \|/,
    );
    assert.match(readme, /\| `NOEXP_LOG_MAX_BYTES` \| whole number, at least 1 \| 209,715,200 \| Log directory cap\. \|/);
    const result = await checkEnvRegistry(root, stripRustTestModules);
    assert.deepEqual(result.findings, []);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("[XC-10] a registry entry the rule cannot read fails instead of being skipped", async () => {
  const root = await fixture({
    "crates/kernel/src/env.rs": "pub const BROKEN: FlagVar = FlagVar { name: \"NOEXP_X\", default: false, doc: \"x\" };\n",
    "README.md": README,
  });
  try {
    const result = await checkEnvRegistry(root, stripRustTestModules);
    assert.deepEqual(
      result.findings.map((f) => f.message.split(":")[0]),
      ["registry entry unreadable"],
    );
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
