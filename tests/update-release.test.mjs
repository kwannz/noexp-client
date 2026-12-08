import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { assetUrl, expectedInstallerName, fixBaseUrl, releaseTargets, signedVersion } from "../clients/update-manifest.mjs";
import { requireUpdatePublicKey, signingOverlay } from "../clients/signing.mjs";
import { clientArgs } from "../clients/build-args.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("scoped signer allows a public-only client build and requires paired keys for signed CI", () => {
  assert.equal(signingOverlay({}), undefined);
  assert.equal(signingOverlay({ NOEXP_UPDATE_PUBLIC_KEY: "public" }), undefined);
  assert.throws(() => signingOverlay({ TAURI_SIGNING_PRIVATE_KEY: "private" }), /public key/i);
  assert.throws(() => signingOverlay({ NOEXP_UPDATE_PUBLIC_KEY: "public", NOEXP_CI_SIGNING: "1" }), /together/);
  assert.deepEqual(signingOverlay({ NOEXP_UPDATE_PUBLIC_KEY: "public", TAURI_SIGNING_PRIVATE_KEY: "private" }),
    { bundle: { createUpdaterArtifacts: true }, plugins: { updater: { pubkey: "public" } } });
});

test("a gray desktop build never gets signed updater artifacts, even on a machine set up for release signing", () => {
  const signingEnv = () => ({ NOEXP_UPDATE_PUBLIC_KEY: "public", TAURI_SIGNING_PRIVATE_KEY: "private", CARGO_TARGET_DIR: "unused" });
  const lastConfig = argv => JSON.parse(argv[argv.lastIndexOf("--config") + 1]);
  // The exact arguments of `pnpm tauri:build:gray`, plus the other ways to switch the gray feature on.
  for (const flags of [
    ["--features", "gray", "--config", "tauri.gray.conf.json"],
    ["--features=app/gray"], ["-f", "custom-protocol,gray"], ["--all-features"], ["--config", "tauri.gray.conf.json"],
  ]) {
    const argv = clientArgs("build", flags, signingEnv());
    assert.deepEqual(lastConfig(argv), { bundle: { createUpdaterArtifacts: false } }, flags.join(" "));
    assert.ok(!argv.join(" ").includes("pubkey"), flags.join(" "));
  }
  // The official build on the same machine still gets the signing overlay last.
  assert.deepEqual(lastConfig(clientArgs("build", [], signingEnv())),
    { bundle: { createUpdaterArtifacts: true }, plugins: { updater: { pubkey: "public" } } });
});

test("stage-release refuses a gray bundle", t => {
  const dir = mkdtempSync(path.join(tmpdir(), "noexp-stage-gray-"));
  deferCleanup(t, () => rmSync(dir, { recursive: true, force: true }));
  const gray = JSON.parse(readFileSync("crates/desktop/tauri.gray.conf.json", "utf8")).productName;
  mkdirSync(path.join(dir, "bundle", "deb"), { recursive: true });
  mkdirSync(path.join(dir, "bundle", "appimage"), { recursive: true });
  writeFileSync(path.join(dir, "bundle", "deb", `${gray}_0.1.0_amd64.deb`), "gray package");
  writeFileSync(path.join(dir, "bundle", "appimage", `${gray}_0.1.0_amd64.AppImage`), "gray package");
  const staged = spawnSync(process.execPath, ["clients/stage-release.mjs", "linux", path.join(dir, "bundle"), path.join(dir, "out")], {
    encoding: "utf8", env: { ...process.env, NOEXP_UPDATE_PUBLIC_KEY: "", TAURI_SIGNING_PRIVATE_KEY: "" },
  });
  assert.notEqual(staged.status, 0);
  assert.match(staged.stderr, /gray build/);
  assert.deepEqual(readdirSync(path.join(dir, "out")), []);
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
  deferCleanup(t, () => rmSync(dir, { recursive: true, force: true }));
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
  deferCleanup(t, () => rmSync(dir, { recursive: true, force: true }));
  const env = { ...process.env };
  delete env.NOEXP_UPDATE_PUBLIC_KEY;
  const run = spawnSync(process.execPath, ["clients/update-manifest.mjs", "--dir", dir, "--base-url", "https://localhost/desktop"], { encoding: "utf8", env });
  assert.equal(run.status, 1);
  assert.match(run.stderr, /NOEXP_UPDATE_PUBLIC_KEY is not set/);
  assert.deepEqual(readdirSync(dir), [], "nothing is written without a public key");
});

test("[REL-GH-01] a GitHub Release feed links each package by its own OS-labeled file name in the release, not by its build folder", () => {
  const base = fixBaseUrl("https://github.com/kwannz/noexp/releases/download/v0.1.0");
  assert.equal(assetUrl(base, ["macos", "universal", "noexp-macos-universal-0.1.0-updater.app.tar.gz"], true),
    "https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-macos-universal-0.1.0-updater.app.tar.gz");
  assert.equal(assetUrl(base, ["windows", "x86_64", "noexp-windows-x64-0.1.0.msi"], true),
    "https://github.com/kwannz/noexp/releases/download/v0.1.0/noexp-windows-x64-0.1.0.msi");
  // A plain static host keeps the build folders.
  assert.equal(assetUrl(fixBaseUrl("https://updates.example.test/desktop"), ["linux", "arm64", "noexp-linux-arm64-0.1.0.deb"], false),
    "https://updates.example.test/desktop/linux/arm64/noexp-linux-arm64-0.1.0.deb");
});

test("expectedInstallerName labels every OS and architecture clearly and stage-release renames before signing", t => {
  assert.equal(expectedInstallerName("macos", "dmg", "universal", "0.1.0"), "noexp-macos-universal-0.1.0.dmg");
  assert.equal(expectedInstallerName("macos", "app", "universal", "0.1.0"), "noexp-macos-universal-0.1.0-updater.app.tar.gz");
  assert.equal(expectedInstallerName("windows", "nsis", "x86_64", "0.1.0"), "noexp-windows-x64-0.1.0-setup.exe");
  assert.equal(expectedInstallerName("windows", "msi", "x86_64", "0.1.0"), "noexp-windows-x64-0.1.0.msi");
  assert.equal(expectedInstallerName("linux", "deb", "x86_64", "0.1.0"), "noexp-linux-x64-0.1.0.deb");
  assert.equal(expectedInstallerName("linux", "appimage", "x86_64", "0.1.0"), "noexp-linux-x64-0.1.0.AppImage");
  assert.equal(expectedInstallerName("linux", "deb", "aarch64", "0.1.0"), "noexp-linux-arm64-0.1.0.deb");
  assert.equal(expectedInstallerName("linux", "appimage", "aarch64", "0.1.0"), "noexp-linux-arm64-0.1.0.AppImage");

  const dir = mkdtempSync(path.join(tmpdir(), "noexp-stage-rename-"));
  deferCleanup(t, () => rmSync(dir, { recursive: true, force: true }));
  const key = path.join(dir, "key");
  execFileSync(process.execPath, [
    "node_modules/@tauri-apps/cli/tauri.js", "signer", "generate", "--ci", "-w", key, "-p", "",
  ], { stdio: "pipe", env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: "", TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" } });
  const pub = readFileSync(key + ".pub", "utf8").trim();
  const priv = readFileSync(key, "utf8");

  mkdirSync(path.join(dir, "bundle", "deb"), { recursive: true });
  mkdirSync(path.join(dir, "bundle", "appimage"), { recursive: true });
  writeFileSync(path.join(dir, "bundle", "deb", "noexp_0.1.0_amd64.deb"), "deb payload");
  writeFileSync(path.join(dir, "bundle", "appimage", "noexp_0.1.0_amd64.AppImage"), "appimage payload");
  const outDir = path.join(dir, "release", "linux", "x86_64");
  const staged = spawnSync(process.execPath, ["clients/stage-release.mjs", "linux", path.join(dir, "bundle"), outDir], {
    encoding: "utf8",
    env: { ...process.env, NOEXP_UPDATE_PUBLIC_KEY: pub, TAURI_SIGNING_PRIVATE_KEY: priv, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" },
  });
  assert.equal(staged.status, 0, staged.stderr);
  assert.deepEqual(readdirSync(outDir).sort(), [
    "noexp-linux-x64-0.1.0.AppImage",
    "noexp-linux-x64-0.1.0.AppImage.sig",
    "noexp-linux-x64-0.1.0.deb",
    "noexp-linux-x64-0.1.0.deb.sig",
  ]);
  for (const name of ["noexp-linux-x64-0.1.0.deb", "noexp-linux-x64-0.1.0.AppImage"]) {
    const file = path.join(outDir, name);
    assert.equal(signedVersion(file, readFileSync(file + ".sig", "utf8").trim(), pub), "0.1.0");
  }
});
