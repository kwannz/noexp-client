// NC-CL-01 / ADR-016: the real check-gray rule against the real repository and against copies of
// its build files with one gray leak each.
import test from "node:test";
import assert from "node:assert/strict";
import { cp, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { checkGrayBuildIsolation } from "../scripts/check-gray.mjs";

const repo = path.resolve(".");
const BUILD_FILES = [
  "Cargo.toml",
  ".github/workflows/release.yml",
  "crates/desktop/tauri.conf.json",
  "crates/desktop/tauri.gray.conf.json",
  ...["kernel", "app", "core", "desktop", "drivers", "net", "server", "store"].map((c) => `crates/${c}/Cargo.toml`),
];

async function fixture(t, mutate) {
  const root = await mkdtemp(path.join(tmpdir(), "noexp-check-gray-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const rel of BUILD_FILES) await cp(path.join(repo, rel), path.join(root, rel), { recursive: true });
  await mutate(root);
  return (await checkGrayBuildIsolation(root)).findings;
}

async function edit(root, rel, change) {
  const file = path.join(root, rel);
  await writeFile(file, change(await readFile(file, "utf8")));
}

test("[NC-CL-01] the real repository keeps gray out of every release path", async () => {
  const result = await checkGrayBuildIsolation(repo);
  assert.equal(result.severity, "error");
  assert.deepEqual(result.findings, []);
});

test("[NC-CL-01] an unchanged copy of the build files passes", async (t) => {
  assert.deepEqual(await fixture(t, async () => {}), []);
});

test("[NC-CL-01] a release workflow that builds gray fails", async (t) => {
  const findings = await fixture(t, (root) => edit(root, ".github/workflows/release.yml", (text) =>
    text.replace("cargo build --release -p server --locked", "cargo build --release -p server --locked --features gray")));
  assert.equal(findings.length, 1);
  assert.equal(findings[0].file, ".github/workflows/release.yml");
});

test("[NC-CL-01] a crate whose default features include gray fails", async (t) => {
  const findings = await fixture(t, (root) => edit(root, "crates/server/Cargo.toml", (text) =>
    text.replace('gray = ["app/gray"]', 'default = ["gray"]\ngray = ["app/gray"]')));
  assert.deepEqual(findings.map((f) => [f.file, f.message.includes('default = ["gray"]')]), [["crates/server/Cargo.toml", true]]);
});

test("[NC-CL-01] a dependency that enables gray-gateway outside the pass-through chain fails", async (t) => {
  const findings = await fixture(t, (root) => edit(root, "crates/net/Cargo.toml", (text) =>
    text.replace('kernel = { path = "../kernel" }', 'kernel = { path = "../kernel", features = ["gray-gateway"] }')));
  assert.equal(findings.length, 1);
  assert.equal(findings[0].file, "crates/net/Cargo.toml");
});

test("[NC-CL-01] a gray bundle sharing the official identifier or producing updates fails", async (t) => {
  const findings = await fixture(t, (root) => edit(root, "crates/desktop/tauri.gray.conf.json", (text) => {
    const config = JSON.parse(text);
    config.identifier = "ai.noexp.workspace";
    config.bundle.createUpdaterArtifacts = true;
    return JSON.stringify(config);
  }));
  assert.equal(findings.length, 2);
  assert.ok(findings.every((f) => f.file === "crates/desktop/tauri.gray.conf.json"));
});
