// CROSS-PLATFORM-PACKAGE-01: exercise the actual packager on temporary files and real archives.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdtemp, mkdir, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { auditPackage, targetPlan, writeInventory, verifyInventory } from "../scripts/package-client.mjs";

async function temporary(t) {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-package-test-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  return dir;
}

test("target selection distinguishes native installers from foreign CLI staging", () => {
  const win = targetPlan("windows-x64", "darwin", "arm64");
  assert.equal(win.triple, "x86_64-pc-windows-gnu");
  assert.equal(win.native, false);
  assert.equal(win.cli, "noexp.exe");
  const arm = targetPlan("linux-arm64", "darwin", "arm64");
  assert.equal(arm.triple, "aarch64-unknown-linux-musl");
  assert.equal(targetPlan("linux-arm64", "linux", "arm64").triple, "aarch64-unknown-linux-gnu");
  assert.equal(targetPlan("macos-x64", "darwin", "arm64").native, false);
  assert.deepEqual(targetPlan("linux-x64", "linux", "x64").bundles, ["deb", "appimage", "rpm"]);
  assert.throws(() => targetPlan("../private"), /Unknown target/);
});

test("inventory verifies every file, rejects edits and unlisted additions", async t => {
  const dir = await temporary(t);
  await writeFile(path.join(dir, "binary"), randomBytes(100));
  await writeInventory(dir, { version: "0.1.0", target: "macos-arm64" });
  await verifyInventory(dir);
  const sums = await readFile(path.join(dir, "SHA256SUMS.txt"), "utf8");
  assert.match(sums, /^[a-f0-9]{64}  binary$/m);
  await writeFile(path.join(dir, "extra"), "unexpected");
  await assert.rejects(verifyInventory(dir), /unlisted|inventory/i);
  await rm(path.join(dir, "extra"));
  await writeFile(path.join(dir, "binary"), "modified");
  await assert.rejects(verifyInventory(dir), /SHA-256|inventory/i);
});

test("security gate rejects sensitive filenames without printing their contents", async t => {
  const dir = await temporary(t);
  for (const name of [".noexp_secret", ".noexp_palace_abc.secret", ".env", ".env.production", "debug.log", "id_ed25519"]) {
    await writeFile(path.join(dir, name), "do-not-print-this-value");
    await assert.rejects(auditPackage(dir), error => /forbidden/i.test(error.message) && !error.message.includes("do-not-print-this-value"));
    await rm(path.join(dir, name));
  }
  await writeFile(path.join(dir, "README.md"), "Credentials belong in .noexp_secret, never the package.\n");
  await auditPackage(dir);
});

test("security gate detects credential values and complete private keys", async t => {
  const dir = await temporary(t);
  const file = path.join(dir, "payload.txt");
  const token = `sk-${randomBytes(32).toString("hex")}`;
  await writeFile(file, token);
  await assert.rejects(auditPackage(dir), error => /credential/i.test(error.message) && !error.message.includes(token));
  await writeFile(file, Buffer.from(token, "utf16le"));
  await assert.rejects(auditPackage(dir), /credential/i);
  await writeFile(file, `-----BEGIN PRIVATE KEY-----\n${randomBytes(96).toString("base64")}\n-----END PRIVATE KEY-----`); // FAKE private key material
  await assert.rejects(auditPackage(dir), /private key/i);
});

test("security gate inspects nested real archives even with an unrelated extension", async t => {
  const dir = await temporary(t);
  const input = path.join(dir, "input");
  const output = path.join(dir, "output");
  await mkdir(input);
  await mkdir(output);
  await writeFile(path.join(input, ".env"), "PRIVATE_VALUE=not-for-release");
  execFileSync("tar", ["-czf", path.join(output, "payload.dat"), "-C", input, "."]);
  await assert.rejects(auditPackage(output), /forbidden/i);
});

test("security gate unpacks a real ZIP on hosts whose tar only supports tar archives", async t => {
  const dir = await temporary(t);
  const input = path.join(dir, "input");
  const output = path.join(dir, "output");
  await mkdir(input);
  await mkdir(output);
  await writeFile(path.join(input, ".env"), "PRIVATE_VALUE=not-for-release");
  const zip = process.platform === "darwin" ? "7zz" : process.platform === "win32" ? "C:\\Program Files\\7-Zip\\7z.exe" : "7z";
  execFileSync(zip, ["a", "-tzip", path.join(output, "payload.dat"), ".env"], { cwd: input, stdio: "pipe" });
  await assert.rejects(auditPackage(output), /forbidden/i);
});

test("security gate rejects escaping symlinks", { skip: process.platform === "win32" }, async t => {
  const dir = await temporary(t);
  await symlink(tmpdir(), path.join(dir, "escape"));
  await assert.rejects(auditPackage(dir), /symlink/i);
});

test("bundled pi verification rejects altered resources inside an actual archive", async t => {
  const dir = await temporary(t);
  const input = path.join(dir, "input");
  const output = path.join(dir, "output");
  await mkdir(path.join(input, "pi/package"), { recursive: true });
  await mkdir(output);
  await writeFile(path.join(input, "pi/package/pi"), "altered bytes");
  execFileSync("tar", ["-czf", path.join(output, "bundle.tar.gz"), "-C", input, "."]);
  await assert.rejects(auditPackage(output, { resources: { binary: "pi", sha256: "0".repeat(64), extensions: [] } }), /SHA-256 mismatch/);
});
