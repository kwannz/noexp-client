/**
 * 职责：CROSS-PLATFORM-PACKAGE-01 三端发布构建、资源装配、解包安全检查与 SHA-256 清单。
 * 边界与依赖：复用 pi-sidecar 与现有 Tauri 入口；调用真实 Cargo、tar、7-Zip、hdiutil。
 * 核心不变量：版本固定 0.1.0；外平台仅声明 CLI staging；检查失败不发布新目录，不输出密钥值。
 */
import { spawn, execFile } from "node:child_process";
import { createReadStream } from "node:fs";
import { cp, lstat, mkdir, mkdtemp, open, readFile, readdir, readlink, rename, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify, parseArgs } from "node:util";
import { assetFor, ensureSidecar, loadManifest, sha256Of, verifyFile, prepareBundle } from "./pi-sidecar.mjs";
import {
  isForbiddenReleaseName,
  scanBufferSecrets,
  verifyPstackBundle,
  verifyPstackTree,
} from "./sync-pstack-skills.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const execFileAsync = promisify(execFile);
const capture = (command, args, options = {}) => execFileAsync(command, args, {
  timeout: 60_000, maxBuffer: 16 * 1024 * 1024, ...options,
});
const VERSION = "0.1.0";
const TARGETS = {
  "macos-arm64": ["darwin", "arm64", "aarch64-apple-darwin"],
  "macos-x64": ["darwin", "x64", "x86_64-apple-darwin"],
  "windows-x64": ["win32", "x64", "x86_64-pc-windows-gnu"],
  "linux-x64": ["linux", "x64", "x86_64-unknown-linux-gnu"],
  "linux-arm64": ["linux", "arm64", "aarch64-unknown-linux-musl"],
};

export function targetPlan(target, host = process.platform, arch = process.arch) {
  const spec = TARGETS[target];
  if (!spec) throw new Error(`Unknown target: ${target}`);
  const [os, cpu, crossTriple] = spec;
  const native = host === os && cpu === arch;
  const triple = native && os === "win32" ? "x86_64-pc-windows-msvc"
    : native && target === "linux-arm64" ? "aarch64-unknown-linux-gnu" : crossTriple;
  return { target, os, arch: cpu, triple, native, cli: os === "win32" ? "noexp.exe" : "noexp",
    pi: `${os === "win32" ? "windows" : os}-${cpu}`,
    bundles: { darwin: ["app", "dmg"], win32: ["msi", "nsis"], linux: ["deb", "appimage", "rpm"] }[os] };
}

async function run(command, args, options = {}) {
  await new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd: root, stdio: "inherit", shell: process.platform === "win32" && command.endsWith(".cmd"), ...options });
    child.once("error", reject);
    child.once("exit", (code, signal) => code === 0 ? resolve()
      : reject(new Error(`${command} failed (${signal ?? code})`)));
  });
}

async function filesUnder(dir, relative = "") {
  const result = [];
  for (const name of (await readdir(path.join(dir, relative))).sort()) {
    const rel = path.posix.join(relative, name);
    const stat = await lstat(path.join(dir, rel));
    if (stat.isDirectory()) result.push(...await filesUnder(dir, rel));
    else result.push({ path: rel, stat });
  }
  return result;
}

async function scanContents(file, label, knownSecrets) {
  let tail = "";
  for await (const bytes of createReadStream(file)) {
    const raw = tail + bytes.toString("latin1");
    // Also inspect ASCII credential material encoded as UTF-16 in Windows payloads.
    const hit = scanBufferSecrets(raw, knownSecrets);
    if (hit) throw new Error(`${hit} in ${label}`);
    tail = raw.slice(-16384);
  }
}

async function archiveKind(file) {
  const handle = await open(file, "r");
  let header;
  try { header = (await handle.read(Buffer.alloc(512), 0, 512, 0)).buffer; }
  finally { await handle.close(); }
  if (/\.dmg$/i.test(file)) return "dmg";
  // GNU tar cannot read ZIP or CPIO. Installers may contain compressed CPIO payloads.
  if (/\.(?:msi|rpm|deb|AppImage|cab|7z|squashfs|zip|cpio)$/i.test(file) || /-setup\.exe$/i.test(file)
    || header.toString("ascii", 0, 4) === "MSCF" || header.toString("ascii", 0, 4) === "hsqs"
    || header.subarray(0, 4).equals(Buffer.from([0x50, 0x4b, 3, 4]))
    || /^07070[127]/.test(header.toString("ascii", 0, 6))) return "7z";
  if (/\.(?:tar|tgz|txz|tbz2|tar\.(?:gz|xz|zst|bz2))$/i.test(file)
    || header.subarray(257, 262).toString() === "ustar") return "tar";
  if (header.subarray(0, 2).equals(Buffer.from([0x1f, 0x8b]))
    || header.subarray(0, 6).equals(Buffer.from([0xfd, 0x37, 0x7a, 0x58, 0x5a, 0]))
    || header.subarray(0, 4).equals(Buffer.from([0x28, 0xb5, 0x2f, 0xfd]))
    || header.toString("ascii", 0, 3) === "BZh") return "7z";
  return null;
}

async function sevenZip() {
  for (const command of ["7zz", "7z", "C:\\Program Files\\7-Zip\\7z.exe"]) {
    try { await capture(command, ["i"]); return command; }
    catch (error) { if (error.code !== "ENOENT") throw error; }
  }
  throw new Error("7-Zip is required to inspect native installers (7zz or 7z)");
}

async function inspectArchive(file, kind, inspect) {
  const work = await mkdtemp(path.join(tmpdir(), "noexp-package-audit-"));
  let mounted = false;
  try {
    if (kind === "dmg") {
      if (process.platform !== "darwin") throw new Error("DMG inspection requires macOS hdiutil");
      await capture("hdiutil", ["attach", "-readonly", "-nobrowse", "-mountpoint", work, file]);
      mounted = true;
    } else if (kind === "tar") {
      const { stdout } = await capture("tar", ["-tf", file], { maxBuffer: 16 * 1024 * 1024 });
      for (const name of stdout.split("\n").filter(Boolean)) {
        if (path.isAbsolute(name) || name.split(/[\\/]/).includes("..")) throw new Error("unsafe archive path");
      }
      await capture("tar", ["-xf", file, "-C", work]);
    } else {
      await capture(await sevenZip(), ["x", "-y", `-o${work}`, file], { maxBuffer: 16 * 1024 * 1024 });
    }
    await inspect(work, kind === "dmg");
  } finally {
    if (mounted) {
      try { await capture("hdiutil", ["detach", work], { timeout: 15_000 }); }
      catch (error) {
        console.warn(`Read-only package audit mount did not detach (${error.code ?? error.signal}); retrying with -force.`);
        await capture("hdiutil", ["detach", "-force", work], { timeout: 30_000 });
      }
    }
    await rm(work, { recursive: true, force: true });
  }
}

/** Fail closed on forbidden files, secret values, escaping links and uninspectable archives. */
export async function auditPackage(dir, { knownSecrets = [], resources } = {}) {
  let count = 0;
  const inspect = async (folder, dmg = false, depth = 0) => {
    if (depth > 8) throw new Error("archive nesting exceeds safety limit");
    for (const entry of await filesUnder(folder)) {
      const label = path.basename(dir) + "/" + entry.path;
      if (isForbiddenReleaseName(entry.path)) throw new Error(`forbidden release file: ${label}`);
      const file = path.join(folder, entry.path);
      if (entry.stat.isSymbolicLink()) {
        const link = await readlink(file);
        if (dmg && entry.path === "Applications" && link === "/Applications") continue;
        const resolved = path.resolve(path.dirname(file), link);
        if (!resolved.startsWith(path.resolve(folder) + path.sep)) throw new Error(`escaping symlink: ${label}`);
        continue;
      }
      if (!entry.stat.isFile()) throw new Error(`unsupported release entry: ${label}`);
      count++;
      if (resources && entry.path.endsWith(`pi/package/${resources.binary}`)) {
        await verifyFile(file, resources.sha256, "bundled pi");
        const resourceRoot = path.resolve(path.dirname(file), "../..");
        for (const extension of resources.extensions) {
          await verifyFile(path.join(resourceRoot, "sidecar/pi-extension", extension.path), extension.sha256, "bundled pi extension");
        }
        if (resources.pstackManifestSha256) {
          const pstackDir = path.join(resourceRoot, "pstack");
          await verifyFile(path.join(pstackDir, "manifest.json"), resources.pstackManifestSha256, "bundled pstack manifest");
          const pstackCheck = await verifyPstackTree(pstackDir);
          if (!pstackCheck.ok) {
            throw new Error(`bundled pstack tree verification failed: ${pstackCheck.findings.map(f => `${f.file}: ${f.message}`).join("; ")}`);
          }
          if (resources.pstackTreeSha256 && pstackCheck.manifest?.treeSha256 !== resources.pstackTreeSha256) {
            throw new Error(`bundled pstack treeSha256 mismatch: expected ${resources.pstackTreeSha256}`);
          }
        }
      }
      await scanContents(file, label, knownSecrets);
      const kind = await archiveKind(file);
      if (kind) await inspectArchive(file, kind, (next, isDmg) => inspect(next, isDmg, depth + 1));
    }
  };
  await inspect(dir);
  return { filesInspected: count, findings: 0 };
}

export async function writeInventory(dir, metadata) {
  if (metadata.version !== VERSION) throw new Error("package version must be 0.1.0");
  const entries = [];
  for (const entry of await filesUnder(dir)) {
    if (["SHA256SUMS.txt", "bundle-manifest.json"].includes(entry.path)) continue;
    if (entry.stat.isSymbolicLink()) entries.push({ path: entry.path, link: await readlink(path.join(dir, entry.path)) });
    else entries.push({ path: entry.path, size: entry.stat.size, sha256: await sha256Of(path.join(dir, entry.path)) });
  }
  await writeFile(path.join(dir, "bundle-manifest.json"), JSON.stringify({ schemaVersion: 1, ...metadata, files: entries }, null, 2) + "\n");
  const manifestHash = await sha256Of(path.join(dir, "bundle-manifest.json"));
  await writeFile(path.join(dir, "SHA256SUMS.txt"), [...entries.filter(e => e.sha256).map(e => `${e.sha256}  ${e.path}`), `${manifestHash}  bundle-manifest.json`].join("\n") + "\n");
}

export async function verifyInventory(dir) {
  const manifest = JSON.parse(await readFile(path.join(dir, "bundle-manifest.json"), "utf8"));
  if (manifest.version !== VERSION) throw new Error("package version must be 0.1.0");
  const sums = (await readFile(path.join(dir, "SHA256SUMS.txt"), "utf8")).trim().split("\n");
  const expected = [...manifest.files.map(f => f.path), "bundle-manifest.json", "SHA256SUMS.txt"].sort();
  const actual = (await filesUnder(dir)).map(e => e.path).sort();
  if (JSON.stringify(expected) !== JSON.stringify(actual)) throw new Error("inventory contains missing or unlisted files");
  const expectedSums = [];
  for (const entry of manifest.files) {
    if (entry.path.split(/[\\/]/).includes("..") || path.isAbsolute(entry.path)) throw new Error("unsafe inventory path");
    const file = path.join(dir, entry.path);
    if (entry.link !== undefined) {
      if (await readlink(file) !== entry.link) throw new Error("inventory symlink mismatch");
    } else {
      await verifyFile(file, entry.sha256, entry.path);
      expectedSums.push(`${entry.sha256}  ${entry.path}`);
    }
  }
  expectedSums.push(`${await sha256Of(path.join(dir, "bundle-manifest.json"))}  bundle-manifest.json`);
  if (JSON.stringify(expectedSums) !== JSON.stringify(sums)) throw new Error("SHA-256 inventory mismatch");
  return manifest;
}

async function checkVersions() {
  for (const name of ["package.json", "crates/desktop/tauri.conf.json"]) {
    if (JSON.parse(await readFile(path.join(root, name), "utf8")).version !== VERSION) throw new Error(`${name}: version must be 0.1.0`);
  }
  const cargo = await readFile(path.join(root, "Cargo.toml"), "utf8");
  if (!/\[workspace\.package\]\s+version = "0\.1\.0"/.test(cargo)) throw new Error("Cargo workspace version must be 0.1.0");
}

async function checkHeader(file, plan) {
  const h = await open(file, "r");
  let b;
  try { b = (await h.read(Buffer.alloc(4096), 0, 4096, 0)).buffer; } finally { await h.close(); }
  if (plan.os === "win32") {
    const pe = b.readUInt32LE(0x3c);
    if (b.toString("ascii", 0, 2) !== "MZ" || pe + 26 > b.length || b.toString("ascii", pe, pe + 4) !== "PE\0\0"
      || b.readUInt16LE(pe + 4) !== 0x8664 || b.readUInt16LE(pe + 24) !== 0x20b) throw new Error("expected x64 PE32+ executable");
  } else if (plan.os === "linux") {
    if (!b.subarray(0, 4).equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46])) || b[4] !== 2
      || b.readUInt16LE(18) !== (plan.arch === "arm64" ? 183 : 62)) throw new Error("expected target ELF64 executable");
  } else if (b.readUInt32LE(0) !== 0xfeedfacf || b.readUInt32LE(4) !== (plan.arch === "arm64" ? 0x100000c : 0x1000007)) {
    throw new Error("expected target Mach-O 64-bit executable");
  }
}

async function buildMacDiskImage(release, arch) {
  // hdiutil produces the real installer without Finder automation or an AppleScript permission prompt.
  const folder = await mkdtemp(path.join(tmpdir(), "noexp-dmg-"));
  try {
    await cp(path.join(release, "bundle/macos/noexp.app"), path.join(folder, "noexp.app"), { recursive: true, verbatimSymlinks: true });
    await symlink("/Applications", path.join(folder, "Applications"));
    const destination = path.join(release, "bundle/dmg");
    await mkdir(destination, { recursive: true });
    await run("hdiutil", ["create", "-volname", "noexp", "-srcfolder", folder, "-format", "UDZO", "-ov",
      path.join(destination, `noexp_${VERSION}_${arch === "arm64" ? "aarch64" : "x64"}.dmg`)]);
  } finally { await rm(folder, { recursive: true, force: true }); }
}

async function packageTarget(plan, options) {
  await checkVersions();
  const pstackCheck = await verifyPstackBundle(root);
  if (!pstackCheck.ok) {
    throw new Error(`bundled pstack verification failed: ${pstackCheck.findings.map(f => `${f.file}: ${f.message}`).join("; ")}`);
  }
  const manifest = await loadManifest(root);
  const asset = assetFor(manifest, plan.pi);
  const sidecar = await ensureSidecar({ root, key: plan.pi, cacheDir: options["pi-cache"] && path.resolve(options["pi-cache"]) });
  if (sidecar.binarySha256 !== asset.binarySha256) throw new Error(`${plan.pi}: verified binarySha256 must be pinned in third_party/pi/manifest.json before building`);
  const targetDir = path.resolve(process.env.CARGO_TARGET_DIR ?? path.join(root, "target"));
  const env = { ...process.env, CARGO_TARGET_DIR: targetDir };
  const release = path.join(targetDir, plan.triple, "release");
  {
    await run(process.platform === "win32" ? "pnpm.cmd" : "pnpm", ["build"], { env });
    await run("cargo", [plan.native ? "build" : "zigbuild", "--locked", "--release", "--target", plan.triple, "-p", "server", "--bins"], { env });
    if (plan.native) {
      await prepareBundle({ root, key: plan.pi, cacheDir: options["pi-cache"] && path.resolve(options["pi-cache"]) });
      // Frontend was already built above. All platform installers share these same resources.
      await run(process.execPath, ["clients/desktop.mjs", "build", "--ci", "--target", plan.triple,
        "--bundles", (plan.os === "darwin" ? ["app"] : plan.bundles).join(","), "--config", JSON.stringify({ build: { beforeBuildCommand: "" } })], { env });
      if (plan.os === "darwin") await buildMacDiskImage(release, plan.arch);
    }
  }
  const outputRoot = path.join(root, "dist-release");
  await mkdir(outputRoot, { recursive: true });
  const stage = await mkdtemp(path.join(outputRoot, `.${plan.target}-`));
  try {
    await cp(path.join(release, plan.cli), path.join(stage, plan.cli));
    const server = plan.os === "win32" ? "server.exe" : "server";
    await cp(path.join(release, server), path.join(stage, server));
    await checkHeader(path.join(stage, plan.cli), plan);
    await checkHeader(path.join(stage, server), plan);
    await cp(path.join(root, "dist"), path.join(stage, "dist"), { recursive: true });
    await cp(path.join(root, "sidecar/pi-extension"), path.join(stage, "sidecar/pi-extension"), { recursive: true });
    await cp(path.join(root, "third_party/pstack"), path.join(stage, "pstack"), { recursive: true });
    await cp(sidecar.dir, path.join(stage, "pi/package"), { recursive: true });
    await cp(path.join(root, "third_party/pi/manifest.json"), path.join(stage, "pi/manifest.json"));
    await cp(path.join(root, "third_party/pi/LICENSE"), path.join(stage, "pi/LICENSE"));
    if (plan.native) {
      await cp(path.join(release, "bundle"), path.join(stage, "bundle"), { recursive: true, verbatimSymlinks: true });
      const desktop = plan.os === "darwin" ? "bundle/macos/noexp.app/Contents/MacOS/desktop" : plan.os === "win32" ? "desktop.exe" : "desktop";
      if (plan.os !== "darwin") await cp(path.join(release, desktop), path.join(stage, desktop));
      await checkHeader(path.join(stage, desktop), plan);
      for (const type of plan.bundles) {
        const folder = type === "app" ? "macos" : type;
        if (!(await readdir(path.join(stage, "bundle", folder))).length) throw new Error(`missing ${type} installer`);
      }
    }
    const extensions = [];
    for (const entry of await filesUnder(path.join(root, "sidecar/pi-extension"))) {
      const sha256 = await sha256Of(path.join(root, "sidecar/pi-extension", entry.path));
      extensions.push({ path: entry.path, sha256 });
      await verifyFile(path.join(stage, "sidecar/pi-extension", entry.path), sha256, entry.path);
    }
    const pstackManifestSha256 = await sha256Of(path.join(root, "third_party/pstack/manifest.json"));
    await verifyFile(path.join(stage, "pstack/manifest.json"), pstackManifestSha256, "bundled pstack manifest");
    await verifyFile(path.join(stage, "pi/package", asset.binary), asset.binarySha256, "bundled pi");
    const knownSecrets = Object.entries(process.env).filter(([k, v]) => /(?:TOKEN|PASSWORD|PRIVATE_KEY|API_KEY|SECRET)$/.test(k) && v.length >= 16).map(([, v]) => v);
    const security = await auditPackage(stage, { knownSecrets, resources: { binary: asset.binary, sha256: asset.binarySha256, extensions, pstackManifestSha256, pstackTreeSha256: pstackCheck.manifest.treeSha256 } });
    const git = await capture("git", ["rev-parse", "HEAD"], { cwd: root });
    const status = await capture("git", ["status", "--porcelain"], { cwd: root });
    await writeInventory(stage, { version: VERSION, target: plan.target, rustTarget: plan.triple,
      sourceCommit: git.stdout.trim(), sourceDirty: Boolean(status.stdout.trim()), build: "built-from-source",
      desktop: plan.native ? "native-installers-built; runtime-acceptance-separate" : "not-built; requires-native-OS-runner",
      pi: { version: manifest.version, platform: plan.pi, archiveSha256: sidecar.archiveSha256, binarySha256: sidecar.binarySha256 },
      pstack: { version: pstackCheck.manifest.version, treeSha256: pstackCheck.manifest.treeSha256, skillCount: pstackCheck.skillCount }, security });
    await verifyInventory(stage);
    const destination = path.join(outputRoot, plan.target);
    await rm(destination, { recursive: true, force: true });
    await rename(stage, destination);
    process.stdout.write(`${destination}\n${plan.native ? "Native installers built; see separate runtime acceptance evidence." : "CLI staging only. Native desktop build and execution remain pending on the target OS."}\n`);
  } finally { await rm(stage, { recursive: true, force: true }); }
}

export async function main(argv = process.argv.slice(2)) {
  const { values } = parseArgs({ args: argv, options: {
    target: { type: "string" }, platform: { type: "string" }, "pi-cache": { type: "string" },
    audit: { type: "string" }, verify: { type: "string" }, help: { type: "boolean", short: "h" },
  } });
  if (values.help) {
    console.log("Usage: node scripts/package-client.mjs --target macos-arm64|macos-x64|windows-x64|linux-x64|linux-arm64|all-host [--pi-cache DIR]\n       --audit DIR | --verify DIR\nall-host builds both macOS architectures on macOS, otherwise the current host architecture.");
    return;
  }
  if (values.audit) { console.log(JSON.stringify(await auditPackage(path.resolve(values.audit)))); return; }
  if (values.verify) { await verifyInventory(path.resolve(values.verify)); await auditPackage(path.resolve(values.verify)); console.log("Inventory and package security verified"); return; }
  const hostFamily = { darwin: "macos", win32: "windows", linux: "linux" }[process.platform];
  if (values.platform && values.platform !== hostFamily) throw new Error(`package:${values.platform} requires a ${values.platform} host; use --target for foreign CLI staging`);
  const targets = values.target === "all-host" ? (process.platform === "darwin" ? ["macos-arm64", "macos-x64"] : [`${hostFamily}-${process.arch}`]) : [values.target];
  const plans = targets.map(t => targetPlan(t));
  await mkdir(path.join(root, ".test-cache"), { recursive: true });
  const lockPath = path.join(root, ".test-cache/package-client.lock");
  const lock = await open(lockPath, "wx");
  try { for (const plan of plans) await packageTarget(plan, values); }
  finally { await lock.close(); await rm(lockPath); }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch(error => { console.error(`package-client: ${error.message}`); process.exitCode = 1; });
}
