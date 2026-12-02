// Collect one Tauri build for CI upload, including installer formats that
// a particular CLI version may not automatically sign.
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { signedVersion } from "./update-manifest.mjs";
import { requireUpdatePublicKey, signingOverlay } from "./signing.mjs";

const [client, bundleDir, destination] = process.argv.slice(2);
const config = new URL("../crates/desktop/tauri.conf.json", import.meta.url);
const version = JSON.parse(readFileSync(config)).version;
// ADR-016: a gray bundle must never be signed with the official update key or staged as a release.
const grayProduct = JSON.parse(readFileSync(new URL("../crates/desktop/tauri.gray.conf.json", import.meta.url))).productName;
const signing = signingOverlay(process.env);
const pubkey = signing ? requireUpdatePublicKey(process.env) : undefined;
const outputs = {
  macos: [["macos", ".app.zip"], ["dmg", ".dmg"], ...(signing ? [["macos", ".app.tar.gz", true]] : [])],
  windows: [["nsis", "-setup.exe", true], ["msi", ".msi", true]],
  linux: [["deb", ".deb", true], ["appimage", ".AppImage", true]],
};
if (!outputs[client] || !destination) throw new Error("Usage: node clients/stage-release.mjs <client> <Tauri bundle dir> <output dir>");
const tauri = fileURLToPath(new URL("./desktop.mjs", import.meta.url));
mkdirSync(destination, { recursive: true });
for (const [folder, suffix, update] of outputs[client]) {
  const dir = path.join(bundleDir, folder);
  const files = readdirSync(dir).filter(name => name.endsWith(suffix));
  if (files.length !== 1) throw new Error("Expected one " + suffix + " in " + dir);
  if (files[0].startsWith(grayProduct)) throw new Error("Refusing to stage the gray build " + files[0] + ": releases are official builds only (ADR-016).");
  const file = path.resolve(dir, files[0]);
  if (signing && update) {
    if (!existsSync(file + ".sig")) {
      execFileSync(process.execPath, [tauri, "signer", "sign", "--app-version", version, file], { stdio: "inherit" });
    }
    const verified = signedVersion(file, readFileSync(file + ".sig", "utf8").trim(), pubkey);
    if (verified !== version) throw new Error("Signed installer version differs from application version.");
    copyFileSync(file + ".sig", path.join(destination, files[0] + ".sig"));
  }
  copyFileSync(file, path.join(destination, files[0]));
}
