/**
 * 职责：`pi` 侧车发行版的唯一下载、离线归档安装与 SHA-256 完整性校验工具。
 * 边界与依赖：仅依赖 Node 标准库与系统 `tar`（Windows 回退 PowerShell `Expand-Archive`），读取 `third_party/pi/manifest.json`，被 `scripts/check-pi-sidecar.mjs` 与构建脚本调用。
 * 核心不变量/约束：绝不编译或篡改上游产物；归档与已固定 `binarySha256` 校验不匹配时立即清理临时文件并失败（fail-closed）；二进制仅落盘于未入库的 `third_party/pi/dist/`。
 */

import { createHash } from "node:crypto";
import { createReadStream, createWriteStream } from "node:fs";
import { chmod, cp, mkdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { execFile } from "node:child_process";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { promisify } from "node:util";
import path from "node:path";
import { fileURLToPath } from "node:url";

const execFileAsync = promisify(execFile);
const scriptsDir = path.dirname(fileURLToPath(import.meta.url));
const defaultRoot = path.resolve(scriptsDir, "..");

export const MANIFEST_PATH = "third_party/pi/manifest.json";
export const CACHE_DIR = "third_party/pi/.cache";
export const DIST_DIR = "third_party/pi/dist";
export const PLATFORMS = [
  "darwin-arm64",
  "darwin-x64",
  "linux-x64",
  "linux-arm64",
  "windows-x64",
  "windows-arm64",
];

export function platformKey(platform = process.platform, arch = process.arch) {
  const os = { darwin: "darwin", linux: "linux", win32: "windows" }[platform];
  const cpu = { arm64: "arm64", x64: "x64" }[arch];
  return os && cpu ? `${os}-${cpu}` : null;
}

function targetPlatform(target) {
  if (!target) return platformKey();
  const os = target.includes("apple-darwin") ? "darwin"
    : target.includes("windows") ? "win32" : target.includes("linux") ? "linux" : null;
  const arch = target.startsWith("aarch64-") ? "arm64" : target.startsWith("x86_64-") ? "x64" : null;
  const key = platformKey(os, arch);
  if (!key) throw new Error(`unsupported pi bundle target: ${target}`);
  return key;
}

/** Prepare the resource directory referenced by Tauri. Never rename or sign upstream pi bytes. */
export async function prepareBundle({ root = defaultRoot, key = targetPlatform(process.env.TAURI_ENV_TARGET_TRIPLE), cacheDir } = {}) {
  const manifest = await loadManifest(root);
  const installed = await ensureSidecar({ root, key, cacheDir });
  const asset = assetFor(manifest, key);
  if (installed.binarySha256 !== asset.binarySha256) {
    throw new Error(`${key}: verified binarySha256 must be pinned before packaging`);
  }
  const bundle = path.join(root, DIST_DIR, "bundle");
  await rm(bundle, { recursive: true, force: true });
  await cp(installed.dir, path.join(bundle, "package"), { recursive: true });
  return bundle;
}

export async function loadManifest(root = defaultRoot) {
  return JSON.parse(await readFile(path.join(root, MANIFEST_PATH), "utf8"));
}

export function assetFor(manifest, key) {
  const asset = manifest?.assets?.[key];
  if (!asset) throw new Error(`pi ${manifest?.version ?? "?"} has no asset for ${key}`);
  return asset;
}

export function releaseUrl(manifest, asset, baseUrl) {
  if (baseUrl) return `${baseUrl.replace(/\/$/, "")}/${asset.asset}`;
  return `${manifest.repository.replace(/\/$/, "")}/releases/download/${manifest.tag}/${asset.asset}`;
}

/** Hash a file by reading it in chunks; no temporary output file is created. */
export async function sha256Of(file) {
  const hash = createHash("sha256");
  await pipeline(createReadStream(file), hash);
  return hash.digest("hex");
}

export async function verifyFile(file, expected, label = "file") {
  const actual = await sha256Of(file);
  if (actual !== expected) {
    throw new Error(`${label} SHA-256 mismatch: expected ${expected}, got ${actual}`);
  }
  return actual;
}

async function exists(file) {
  try {
    await stat(file);
    return true;
  } catch {
    return false;
  }
}

async function run(command, args, options = {}) {
  try {
    return await execFileAsync(command, args, {
      maxBuffer: 16 * 1024 * 1024,
      windowsHide: true,
      ...options,
    });
  } catch (error) {
    const detail = [error.stderr, error.stdout].filter(Boolean).join("\n").trim();
    throw new Error(`${command} failed${detail ? `: ${detail}` : `: ${error.message}`}`);
  }
}

/**
 * Downloads an archive unless `archive` is given, then verifies it against the manifest.
 * Returns the archive path; the cache file is kept for later installs.
 */
export async function ensureArchive({
  root = defaultRoot,
  manifest,
  key,
  cacheDir = path.join(root, CACHE_DIR),
  archive,
  baseUrl,
  fetchImpl,
}) {
  const asset = assetFor(manifest, key);
  if (archive) {
    const actual = await verifyFile(archive, asset.sha256, asset.asset);
    return { archive, asset, archiveSha256: actual, cached: false };
  }
  const cached = path.join(cacheDir, asset.asset);
  if (await exists(cached)) {
    try {
      const actual = await verifyFile(cached, asset.sha256, asset.asset);
      return { archive: cached, asset, archiveSha256: actual, cached: true };
    } catch {
      await rm(cached, { force: true });
    }
  }
  const url = releaseUrl(manifest, asset, baseUrl);
  await downloadTo(url, cached, asset.sha256, fetchImpl);
  return { archive: cached, asset, archiveSha256: asset.sha256, cached: true };
}

async function downloadTo(url, destination, expected, fetchImpl = fetch) {
  const response = await fetchImpl(url, {
    redirect: "follow",
    signal: AbortSignal.timeout(10 * 60 * 1000),
  });
  if (!response.ok) throw new Error(`download ${url} returned HTTP ${response.status}`);
  if (!response.body) throw new Error(`download ${url} returned no body`);
  await mkdir(path.dirname(destination), { recursive: true });
  const partial = `${destination}.part-${process.pid}-${Date.now()}`;
  try {
    await pipeline(Readable.fromWeb(response.body), createWriteStream(partial));
    await verifyFile(partial, expected, path.basename(destination));
    await rename(partial, destination);
  } catch (error) {
    await rm(partial, { force: true }).catch(() => {});
    throw error;
  }
}

async function extract(archive, format, destination) {
  await mkdir(destination, { recursive: true });
  if (format === "tar.gz") {
    await run("tar", ["-xzf", archive, "-C", destination]);
    return;
  }
  if (format !== "zip") throw new Error(`unsupported pi archive format: ${format}`);
  try {
    await run("tar", ["-xf", archive, "-C", destination]);
  } catch {
    const escapedArchive = archive.replace(/'/g, "''");
    const escapedDestination = destination.replace(/'/g, "''");
    await run("powershell", [
      "-NoProfile",
      "-NonInteractive",
      "-Command",
      `Expand-Archive -LiteralPath '${escapedArchive}' -DestinationPath '${escapedDestination}' -Force`,
    ]);
  }
}

async function packageRoot(extracted, asset) {
  const root = asset.packageDir === "." ? extracted : path.join(extracted, asset.packageDir);
  if (!(await exists(root))) {
    throw new Error(
      `pi archive did not contain ${asset.packageDir === "." ? "the package" : asset.packageDir}`,
    );
  }
  const binary = path.join(root, asset.binary);
  if (!(await exists(binary))) {
    throw new Error(`pi package does not contain ${asset.binary}`);
  }
  return root;
}

/**
 * Verifies (or downloads), extracts and installs one target under `distDir/<key>/package`.
 * The previous install is replaced only after the new one is complete and binary hashes match.
 */
export async function ensureSidecar({
  root = defaultRoot,
  key = platformKey(),
  manifest,
  cacheDir = path.join(root, CACHE_DIR),
  distDir = path.join(root, DIST_DIR),
  archive,
  baseUrl,
  fetchImpl,
} = {}) {
  if (!key) throw new Error(`unsupported host platform ${process.platform}/${process.arch}`);
  const resolved = manifest ?? (await loadManifest(root));
  const asset = assetFor(resolved, key);
  const archiveInfo = await ensureArchive({
    root,
    manifest: resolved,
    key,
    cacheDir,
    archive,
    baseUrl,
    fetchImpl,
  });
  const work = path.join(cacheDir, `extract-${key}-${process.pid}-${Date.now()}`);
  const staging = path.join(distDir, `${key}.tmp-${process.pid}-${Date.now()}`);
  try {
    await extract(archiveInfo.archive, asset.format, work);
    const packageDir = await packageRoot(work, asset);
    await mkdir(path.dirname(staging), { recursive: true });
    await cp(packageDir, path.join(staging, "package"), { recursive: true });
    const binary = path.join(staging, "package", asset.binary);
    if (!key.startsWith("windows-")) await chmod(binary, 0o755);
    const binarySha256 = await sha256Of(binary);
    if (asset.binarySha256 && binarySha256 !== asset.binarySha256) {
      throw new Error(
        `${key} binary SHA-256 mismatch: expected ${asset.binarySha256}, got ${binarySha256}`,
      );
    }
    await writeFile(
      path.join(staging, "installed.json"),
      `${JSON.stringify(
        {
          version: resolved.version,
          platform: key,
          archive: asset.asset,
          archiveSha256: archiveInfo.archiveSha256,
          binary: asset.binary,
          binarySha256,
          installedAt: new Date().toISOString(),
        },
        null,
        2,
      )}\n`,
    );
    const destination = path.join(distDir, key);
    await rm(destination, { recursive: true, force: true });
    await rename(staging, destination);
    return {
      dir: path.join(destination, "package"),
      binary: path.join(destination, "package", asset.binary),
      version: resolved.version,
      archiveSha256: archiveInfo.archiveSha256,
      binarySha256,
    };
  } catch (error) {
    await rm(staging, { recursive: true, force: true }).catch(() => {});
    throw error;
  } finally {
    await rm(work, { recursive: true, force: true }).catch(() => {});
  }
}

/** The install record of one target, or null when it is not installed. */
export async function installedSidecar({
  root = defaultRoot,
  key = platformKey(),
  distDir = path.join(root, DIST_DIR),
} = {}) {
  if (!key) return null;
  const dir = path.join(distDir, key);
  try {
    const record = JSON.parse(await readFile(path.join(dir, "installed.json"), "utf8"));
    const binary = path.join(dir, "package", record.binary);
    return { ...record, dir: path.join(dir, "package"), binary };
  } catch {
    return null;
  }
}

/** Verifies the install record, the installed binary (incl. pinned manifest binarySha256) and cached archive. */
export async function checkInstalled({
  root = defaultRoot,
  key = platformKey(),
  manifest = null,
  distDir = path.join(root, DIST_DIR),
  cacheDir = path.join(root, CACHE_DIR),
} = {}) {
  const record = await installedSidecar({ root, key, distDir });
  if (!record) return { installed: false, findings: [] };
  const findings = [];
  if (!(await exists(record.binary))) {
    findings.push(`${key}: installed record names a missing binary ${record.binary}`);
    return { installed: true, findings };
  }
  const resolved = manifest ?? (await loadManifest(root).catch(() => null));
  const pinnedBinarySha256 = resolved?.assets?.[key]?.binarySha256;
  const actual = await sha256Of(record.binary);
  if (actual !== record.binarySha256) {
    findings.push(
      `${key}: installed binary SHA-256 mismatch: expected ${record.binarySha256}, got ${actual}`,
    );
  }
  if (pinnedBinarySha256 && actual !== pinnedBinarySha256) {
    findings.push(
      `${key}: installed binary SHA-256 does not match manifest binarySha256: expected ${pinnedBinarySha256}, got ${actual}`,
    );
  }
  const cached = path.join(cacheDir, record.archive);
  if (await exists(cached)) {
    const archiveActual = await sha256Of(cached);
    if (archiveActual !== record.archiveSha256) {
      findings.push(
        `${key}: cached archive SHA-256 mismatch: expected ${record.archiveSha256}, got ${archiveActual}`,
      );
    }
  }
  return { installed: true, findings, record };
}

function parseArgs(argv) {
  const options = { check: false, require: false, offline: false };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    switch (arg) {
      case "--platform":
        options.platform = argv[++index];
        break;
      case "--out":
        options.distDir = path.resolve(argv[++index]);
        break;
      case "--cache":
        options.cacheDir = path.resolve(argv[++index]);
        break;
      case "--archive":
        options.archive = path.resolve(argv[++index]);
        break;
      case "--base-url":
        options.baseUrl = argv[++index];
        break;
      case "--offline":
        options.offline = true;
        break;
      case "--check":
        options.check = true;
        break;
      case "--prepare-bundle":
        options.prepareBundle = true;
        break;
      case "--require":
        options.require = true;
        break;
      case "--help":
      case "-h":
        options.help = true;
        break;
      default:
        throw new Error(`unknown argument: ${arg}`);
    }
  }
  return options;
}

export async function main(argv = process.argv.slice(2), root = defaultRoot) {
  const options = parseArgs(argv);
  if (options.help) {
    process.stdout.write(
      "Usage: node scripts/pi-sidecar.mjs [--platform <key>] [--out <dir>] [--cache <dir>]\n" +
        "       [--archive <file>] [--base-url <url>] [--offline] [--check] [--require] [--prepare-bundle]\n",
    );
    return 0;
  }
  const key = options.platform ?? platformKey();
  if (!key) throw new Error(`unsupported host platform ${process.platform}/${process.arch}`);
  if (options.prepareBundle) {
    process.stdout.write(`${await prepareBundle({ root, key: options.platform ?? targetPlatform(process.env.TAURI_ENV_TARGET_TRIPLE), cacheDir: options.cacheDir })}\n`);
    return 0;
  }
  if (options.check) {
    const result = await checkInstalled({
      root,
      key,
      distDir: options.distDir ?? path.join(root, DIST_DIR),
      cacheDir: options.cacheDir ?? path.join(root, CACHE_DIR),
    });
    if (result.findings.length > 0) {
      for (const finding of result.findings) process.stderr.write(`${finding}\n`);
      return 1;
    }
    if (!result.installed) {
      if (options.require) {
        process.stderr.write(`pi sidecar ${key} is not installed\n`);
        return 1;
      }
      process.stdout.write(`pi sidecar ${key}: not installed\n`);
      return 0;
    }
    process.stdout.write(`pi sidecar ${key}: ${result.record.version} verified\n`);
    return 0;
  }
  if (options.offline && !options.archive) {
    const checked = await checkInstalled({
      root,
      key,
      distDir: options.distDir ?? path.join(root, DIST_DIR),
    });
    if (checked.findings.length) throw new Error(checked.findings.join("\n"));
    if (checked.installed) {
      process.stdout.write(`${checked.record.binary}\n`);
      return 0;
    }
    throw new Error("--offline needs an installed sidecar or --archive");
  }
  const installed = await ensureSidecar({
    root,
    key,
    distDir: options.distDir,
    cacheDir: options.cacheDir,
    archive: options.archive,
    baseUrl: options.baseUrl,
  });
  process.stdout.write(`${installed.binary}\n`);
  return 0;
}

const isCliEntry =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isCliEntry) {
  main().then(
    (code) => {
      process.exitCode = code;
    },
    (error) => {
      process.stderr.write(`pi-sidecar: ${error.message}\n`);
      process.exitCode = 1;
    },
  );
}
