/**
 * 职责：收集 Tauri 单平台构建产物，统一重命名为按系统标记的文件名，并在签名模式下使用官方更新私钥重签与验签。
 * 边界与依赖：复用 `clients/update-manifest.mjs::expectedInstallerName` / `signedVersion` 与 `clients/desktop.mjs` 签名器。
 * 核心不变量/约束：拒绝灰度产品包（ADR-016）；传给 `desktop.mjs` 的目标路径必须为绝对路径（防内部 `chdir` 错位）；重命名后必须同步重签保证 `file:<basename>` 严格一致。
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { expectedInstallerName, signedVersion } from "./update-manifest.mjs";
import { requireUpdatePublicKey, signingOverlay } from "./signing.mjs";

const [client, bundleDir, destination] = process.argv.slice(2);
const config = new URL("../crates/desktop/tauri.conf.json", import.meta.url);
const version = JSON.parse(readFileSync(config)).version;
// ADR-016: a gray bundle must never be signed with the official update key or staged as a release.
const grayProduct = JSON.parse(readFileSync(new URL("../crates/desktop/tauri.gray.conf.json", import.meta.url))).productName;
const signing = signingOverlay(process.env);
const pubkey = signing ? requireUpdatePublicKey(process.env) : undefined;
const outputs = {
  macos: [["dmg", ".dmg", "dmg", false], ...(signing ? [["macos", ".app.tar.gz", "app", true]] : [])],
  windows: [["nsis", "-setup.exe", "nsis", true], ["msi", ".msi", "msi", true]],
  linux: [["deb", ".deb", "deb", true], ["appimage", ".AppImage", "appimage", true]],
};
if (!outputs[client] || !destination) throw new Error("Usage: node clients/stage-release.mjs <client> <Tauri bundle dir> <output dir>");

function detectArch(clientName, destDir, sourceFile) {
  if (clientName === "macos") return "universal";
  const folder = path.basename(path.resolve(destDir)).toLowerCase();
  if (folder === "arm64" || folder === "aarch64") return "arm64";
  if (folder === "x86_64" || folder === "x64" || folder === "amd64") return "x64";
  if (/(?:^|[_-])(?:arm64|aarch64)(?:[_.-]|$)/i.test(sourceFile)) return "arm64";
  if (/(?:^|[_-])(?:amd64|x64|x86_64)(?:[_.-]|$)/i.test(sourceFile)) return "x64";
  throw new Error("Cannot determine architecture for " + sourceFile);
}

const tauri = fileURLToPath(new URL("./desktop.mjs", import.meta.url));
mkdirSync(destination, { recursive: true });
for (const [folder, suffix, kind, update] of outputs[client]) {
  const dir = path.join(bundleDir, folder);
  const files = readdirSync(dir).filter(name => name.endsWith(suffix));
  if (files.length !== 1) throw new Error("Expected one " + suffix + " in " + dir);
  if (files[0].startsWith(grayProduct)) throw new Error("Refusing to stage the gray build " + files[0] + ": releases are official builds only (ADR-016).");
  const file = path.resolve(dir, files[0]);
  const arch = detectArch(client, destination, files[0]);
  const targetName = expectedInstallerName(client, kind, arch, version);
  const destFile = path.resolve(destination, targetName);
  copyFileSync(file, destFile);
  if (signing && update) {
    execFileSync(process.execPath, [tauri, "signer", "sign", "--app-version", version, destFile], { stdio: "inherit" });
    const verified = signedVersion(destFile, readFileSync(destFile + ".sig", "utf8").trim(), pubkey);
    if (verified !== version) throw new Error("Signed installer version differs from application version.");
  }
}
