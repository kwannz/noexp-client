// Acceptance checks against a complete, signed directory. The originals are read-only.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, constants, existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const original = process.argv[2] && path.resolve(process.argv[2]);
if (!original) throw new Error("Usage: node clients/test-release.mjs <signed release directory>");
const stage = mkdtempSync(path.join(tmpdir(), "noexp-release-test-"));
const cli = fileURLToPath(new URL("./update-manifest.mjs", import.meta.url));
const check = (...args) => execFileSync(process.execPath, [cli, "--dir", stage, "--base-url", "https://127.0.0.1/acceptance/", ...args], { stdio: "pipe" });
function place(source, dest) {
  mkdirSync(path.dirname(dest), { recursive: true });
  try { linkSync(source, dest); }
  catch (error) {
    if (!["EXDEV", "EPERM", "ENOTSUP"].includes(error.code)) throw error;
    copyFileSync(source, dest, constants.COPYFILE_FICLONE);
  }
}
try {
  for (const os of ["linux", "macos", "windows"]) {
    for (const entry of readdirSync(path.join(original, os), { recursive: true, withFileTypes: true })) {
      if (!entry.isFile() || !/\.(?:AppImage|deb|app\.tar\.gz|msi|exe)(?:\.sig)?$/.test(entry.name)) continue;
      const file = path.join(entry.parentPath, entry.name);
      place(file, path.join(stage, path.relative(original, file)));
    }
  }
  check();
  const output = path.join(stage, "latest.json");
  const initial = readFileSync(output, "utf8");
  const { version, platforms } = JSON.parse(initial);
  assert.deepEqual(platforms["darwin-aarch64"], platforms["darwin-x86_64"]);
  for (const arch of ["aarch64", "x86_64"]) {
    assert.equal(platforms["linux-" + arch], undefined);
    assert.ok(platforms["linux-" + arch + "-deb"].url.endsWith(".deb"));
    assert.ok(platforms["linux-" + arch + "-appimage"].url.endsWith(".AppImage"));
  }
  assert.ok(platforms["windows-x86_64-nsis"].url.endsWith("-setup.exe"));
  assert.ok(platforms["windows-x86_64-msi"].url.endsWith(".msi"));
  assert.equal(platforms["windows-x86_64"], undefined);
  // A GitHub Release lists its assets flat: every target must link a distinct file by name alone.
  check("--flat");
  const flat = JSON.parse(readFileSync(output, "utf8")).platforms;
  for (const [target, { url }] of Object.entries(flat)) {
    const name = decodeURIComponent(new URL(url).pathname.slice("/acceptance/".length));
    assert.ok(!name.includes("/") && path.basename(new URL(platforms[target].url).pathname) === encodeURIComponent(name), target);
  }
  check();
  assert.equal(readFileSync(output, "utf8"), initial);
  const artifact = target => path.join(stage, decodeURIComponent(new URL(platforms[target].url).pathname.slice("/acceptance/".length)));
  const deb = artifact("linux-x86_64-deb");
  const reject = (pattern, ...args) => {
    assert.throws(() => check(...args), error => pattern.test(error.stderr?.toString()));
    assert.equal(readFileSync(output, "utf8"), initial);
  };
  const msi = artifact("windows-x86_64-msi");
  const away = path.join(stage, path.basename(msi));
  renameSync(msi + ".sig", away + ".sig");
  reject(/Missing regular signature/);
  renameSync(msi, away);
  reject(/Missing signed updater targets: windows-x86_64-msi/);
  renameSync(output, output + ".previous");
  assert.throws(() => check(), error => /Missing signed updater targets: windows-x86_64-msi/.test(error.stderr?.toString()));
  assert.equal(existsSync(output), false);
  renameSync(output + ".previous", output);
  for (const ext of ["", ".sig"]) renameSync(away + ext, msi + ext);
  reject(/version differs/, "--version", version + "-unexpected");
  const duplicate = path.join(stage, "linux", "duplicate", path.basename(deb));
  for (const ext of ["", ".sig"]) place(deb + ext, duplicate + ext);
  reject(/Duplicate updater target/);
  rmSync(path.dirname(duplicate), { recursive: true });
  const wrong = path.join(stage, "linux", "arm64", path.basename(deb));
  mkdirSync(path.dirname(wrong), { recursive: true });
  for (const ext of ["", ".sig"]) renameSync(deb + ext, wrong + ext);
  reject(/wrong architecture/);
  for (const ext of ["", ".sig"]) rmSync(wrong + ext);
  reject(/Missing signed updater targets/);
  process.stdout.write("Verified complete feed and rejected conflicting version, duplicate, misplaced target, unsigned MSI, missing MSI and missing Debian package.\n");
} finally {
  rmSync(stage, { recursive: true, force: true });
}
