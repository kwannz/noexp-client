import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fixBaseUrl, releaseTargets, signedVersion } from "../clients/update-manifest.mjs";
import { requireUpdatePublicKey, signingOverlay } from "../clients/signing.mjs";

test("scoped signer allows a public-only client build and requires paired keys for signed CI", () => {
  assert.equal(signingOverlay({}), undefined);
  assert.equal(signingOverlay({ NOEXP_UPDATE_PUBLIC_KEY: "public" }), undefined);
  assert.throws(() => signingOverlay({ TAURI_SIGNING_PRIVATE_KEY: "private" }), /public key/i);
  assert.throws(() => signingOverlay({ NOEXP_UPDATE_PUBLIC_KEY: "public", NOEXP_CI_SIGNING: "1" }), /together/);
  assert.deepEqual(signingOverlay({ NOEXP_UPDATE_PUBLIC_KEY: "public", TAURI_SIGNING_PRIVATE_KEY: "private" }),
    { bundle: { createUpdaterArtifacts: true }, plugins: { updater: { pubkey: "public" } } });
});

test("release base is an explicit HTTPS directory and targets retain the native Linux package kind", () => {
  assert.equal(fixBaseUrl("https://localhost:9443/desktop").href, "https://localhost:9443/desktop/");
  for (const bad of ["http://localhost", "https://a:b@localhost", "https://localhost?q=a", "https://localhost/#x", "https:relative"]) {
    assert.throws(() => fixBaseUrl(bad), /HTTPS/);
  }
  assert.deepEqual(releaseTargets("linux", "deb", ["aarch64"]), ["linux-aarch64-deb"]);
  assert.deepEqual(releaseTargets("linux", "appimage", ["x86_64"]), ["linux-x86_64-appimage"]);
  assert.deepEqual(releaseTargets("macos", "app", ["x86_64", "aarch64"]), ["darwin-x86_64", "darwin-aarch64"]);
});

test("checks official Tauri file and trusted version signatures, and rejects a changed payload, version or filename", t => {
  const dir = mkdtempSync(path.join(tmpdir(), "noexp-signer-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const signer = (...args) => execFileSync(process.execPath, [
    "node_modules/@tauri-apps/cli/tauri.js", "signer", ...args,
  ], { stdio: "pipe", env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: "", TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" } });
  const key = path.join(dir, "key");
  const file = path.join(dir, "update.bin");
  signer("generate", "--ci", "-w", key, "-p", "");
  writeFileSync(file, "a real signed file");
  // Pass file contents through the environment. CLI signing does not print our private key.
  const sign = (...extra) => execFileSync(process.execPath, [
    "node_modules/@tauri-apps/cli/tauri.js", "signer", "sign", ...extra, file,
  ], { stdio: "pipe", env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: readFileSync(key, "utf8"), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" } });
  sign("--app-version", "0.1.0");
  const sig = readFileSync(file + ".sig", "utf8").trim();
  const pub = readFileSync(key + ".pub", "utf8").trim();
  assert.equal(signedVersion(file, sig, pub), "0.1.0");
  execFileSync(process.execPath, ["clients/desktop.mjs", "signer", "sign", "--app-version", "0.1.0", file], {
    stdio: "pipe", env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" },
  });
  assert.equal(signedVersion(file, readFileSync(file + ".sig", "utf8").trim(), pub), "0.1.0");
  const changed = Buffer.from(sig, "base64").toString().replace("version:0.1.0", "version:0.2.0");
  assert.throws(() => signedVersion(file, Buffer.from(changed).toString("base64"), pub), /signature/i);
  const renamed = path.join(dir, "renamed.bin");
  writeFileSync(renamed, readFileSync(file));
  assert.throws(() => signedVersion(renamed, sig, pub), /filename/i);
  writeFileSync(file, "different contents");
  assert.throws(() => signedVersion(file, sig, pub), /signature/i);
  sign();
  assert.throws(() => signedVersion(file, readFileSync(file + ".sig", "utf8").trim(), pub), /version/i);
});

test("one reader returns the trimmed updater public key and names the variable when it is missing", t => {
  assert.equal(requireUpdatePublicKey({ NOEXP_UPDATE_PUBLIC_KEY: "  public\n" }), "public");
  for (const env of [{}, { NOEXP_UPDATE_PUBLIC_KEY: "   " }]) {
    assert.throws(() => requireUpdatePublicKey(env), /NOEXP_UPDATE_PUBLIC_KEY is not set/);
  }
  const dir = mkdtempSync(path.join(tmpdir(), "noexp-manifest-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const env = { ...process.env };
  delete env.NOEXP_UPDATE_PUBLIC_KEY;
  const run = spawnSync(process.execPath, ["clients/update-manifest.mjs", "--dir", dir, "--base-url", "https://localhost/desktop"], { encoding: "utf8", env });
  assert.equal(run.status, 1);
  assert.match(run.stderr, /NOEXP_UPDATE_PUBLIC_KEY is not set/);
  assert.deepEqual(readdirSync(dir), [], "nothing is written without a public key");
});
