/**
 * 职责：静态检查 #24（PI-CORE-01 / ADR-018），离线验证 `third_party/pi/` 固定版本清单与 `third_party/pstack/` 内置技能包的哈希与安全完整性。
 * 边界与依赖：复用 `scripts/pi-sidecar.mjs` 与 `scripts/sync-pstack-skills.mjs`，被 `scripts/check.mjs` 并行调用，零网络访问。
 * 核心不变量/约束：不要求全新工作树已解压 `third_party/pi/dist/`（完全离线可通过）；`darwin-arm64` 必须固定 `binarySha256`；主仓库同时强制校验 `third_party/pstack/` 整树 SHA-256、UI 禁用词与安全扫描。
 */

import { readFile, stat } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { PLATFORMS, checkInstalled, installedSidecar, sha256Of } from "./pi-sidecar.mjs";
import { verifyPstackBundle } from "./sync-pstack-skills.mjs";

const SHA256 = /^[0-9a-f]{64}$/;
const VERSION = /^\d+\.\d+\.\d+$/;
const REPOSITORY_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

async function exists(file) {
  try {
    await stat(file);
    return true;
  } catch {
    return false;
  }
}

async function readJson(file) {
  return JSON.parse(await readFile(file, "utf8"));
}

async function checkPiDir(rootDir, add) {
  const manifestFile = path.join(rootDir, "third_party/pi/manifest.json");
  if (!(await exists(path.join(rootDir, "third_party/pi"))) || !(await exists(manifestFile))) {
    add("third_party/pi/manifest.json", 1, "missing; the client needs a pinned pi release");
    return;
  }

  let manifest;
  try {
    manifest = await readJson(manifestFile);
  } catch (error) {
    add("third_party/pi/manifest.json", 1, `cannot read: ${error.message}`);
    return;
  }

  if (manifest.schemaVersion !== 1) add("third_party/pi/manifest.json", 1, "schemaVersion must be 1");
  if (!VERSION.test(String(manifest.version))) {
    add("third_party/pi/manifest.json", 1, "version must be a stable x.y.z release");
  }
  if (manifest.tag !== `v${manifest.version}`) {
    add("third_party/pi/manifest.json", 1, "tag must be v<version>");
  }
  if (!/^https:\/\/github\.com\/[^/]+\/[^/]+$/.test(String(manifest.repository))) {
    add("third_party/pi/manifest.json", 1, "repository must be an https GitHub repository");
  }
  if (manifest.license !== "MIT") {
    add("third_party/pi/manifest.json", 1, "only the MIT-licensed pi release may be bundled");
  }
  if (!String(manifest.copyright ?? "").includes("Earendil")) {
    add("third_party/pi/manifest.json", 1, "copyright must name the upstream copyright holder");
  }

  const source = manifest.source;
  if (!source || source.asset !== `pi-${manifest.version}-source.tar.gz`) {
    add("third_party/pi/manifest.json", 1, "source.asset must be pi-<version>-source.tar.gz");
  } else {
    if (!SHA256.test(String(source.sha256))) {
      add("third_party/pi/manifest.json", 1, "source.sha256 must be 64 lowercase hex digits");
    }
    if (!(Number.isInteger(source.size) && source.size > 0)) {
      add("third_party/pi/manifest.json", 1, "source.size must be a positive integer");
    }
  }

  const assets = manifest.assets && typeof manifest.assets === "object" ? manifest.assets : {};
  const keys = Object.keys(assets).sort();
  if (keys.join(",") !== [...PLATFORMS].sort().join(",")) {
    add("third_party/pi/manifest.json", 1, `assets must list exactly: ${PLATFORMS.join(", ")}`);
  }

  const seenAssets = new Set();
  const seenHashes = new Set();
  const seenBinaryHashes = new Set();
  for (const key of PLATFORMS) {
    const asset = assets[key];
    const file = "third_party/pi/manifest.json";
    if (!asset) {
      add(file, 1, `${key}: missing asset entry`);
      continue;
    }
    if (typeof asset.asset !== "string" || !asset.asset) {
      add(file, 1, `${key}: asset must be a file name`);
    }
    if (!SHA256.test(String(asset.sha256))) {
      add(file, 1, `${key}: sha256 must be 64 lowercase hex digits`);
    }
    if (key === "darwin-arm64" && !asset.binarySha256) {
      add(file, 1, `${key}: binarySha256 must be pinned in manifest.json`);
    }
    if (asset.binarySha256 !== undefined && asset.binarySha256 !== null) {
      if (!SHA256.test(String(asset.binarySha256))) {
        add(file, 1, `${key}: binarySha256 must be 64 lowercase hex digits`);
      } else if (seenBinaryHashes.has(asset.binarySha256)) {
        add(file, 1, `${key}: duplicate binarySha256 ${asset.binarySha256}`);
      } else {
        seenBinaryHashes.add(asset.binarySha256);
      }
    }
    if (!(Number.isInteger(asset.size) && asset.size > 0)) {
      add(file, 1, `${key}: size must be a positive integer`);
    }
    if (seenAssets.has(asset.asset)) add(file, 1, `${key}: duplicate asset ${asset.asset}`);
    seenAssets.add(asset.asset);
    if (seenHashes.has(asset.sha256)) add(file, 1, `${key}: duplicate SHA-256 ${asset.sha256}`);
    seenHashes.add(asset.sha256);
    const windows = key.startsWith("windows-");
    if (windows) {
      if (asset.format !== "zip") add(file, 1, `${key}: Windows releases are zip archives`);
      if (asset.binary !== "pi.exe") add(file, 1, `${key}: Windows executable is pi.exe`);
      if (asset.packageDir !== ".") add(file, 1, `${key}: Windows archive has no wrapper directory`);
    } else {
      if (asset.format !== "tar.gz") add(file, 1, `${key}: Unix releases are tar.gz archives`);
      if (asset.binary !== "pi") add(file, 1, `${key}: Unix executable is pi`);
      if (asset.packageDir !== "pi") add(file, 1, `${key}: Unix archive extracts into pi/`);
    }
  }

  const licenseFile = path.join(rootDir, "third_party/pi/LICENSE");
  if (!(await exists(licenseFile))) {
    add("third_party/pi/LICENSE", 1, "missing upstream MIT license");
  } else {
    const license = await readFile(licenseFile, "utf8");
    if (!license.includes("MIT License")) {
      add("third_party/pi/LICENSE", 1, "must contain the MIT License text");
    }
    if (!license.includes(String(manifest.copyright ?? ""))) {
      add("third_party/pi/LICENSE", 1, "must contain the upstream copyright line");
    }
  }

  const readme = path.join(rootDir, "third_party/pi/README.md");
  if (!(await exists(readme))) add("third_party/pi/README.md", 1, "missing the pin/update notes");

  // Installed packages are optional on a fresh clone, but every one that exists must verify.
  for (const key of PLATFORMS) {
    const record = await installedSidecar({ root: rootDir, key });
    if (!record) continue;
    if (record.version !== manifest.version) {
      add(
        `third_party/pi/dist/${key}/installed.json`,
        1,
        `installed ${record.version} does not match pinned ${manifest.version}`,
      );
    }
    if (record.archiveSha256 !== assets[key]?.sha256) {
      add(
        `third_party/pi/dist/${key}/installed.json`,
        1,
        "installed archive hash does not match the manifest",
      );
    }
    if (assets[key]?.binarySha256 && record.binarySha256 !== assets[key].binarySha256) {
      add(
        `third_party/pi/dist/${key}/installed.json`,
        1,
        "installed binary hash does not match manifest binarySha256",
      );
    }
    const result = await checkInstalled({ root: rootDir, key, manifest });
    for (const finding of result.findings) add(`third_party/pi/dist/${key}`, 1, finding);
  }

  // A cached source archive, when present, must match too.
  const sourceCache = path.join(rootDir, "third_party/pi/.cache", source?.asset ?? "");
  if (source?.asset && (await exists(sourceCache))) {
    const actual = await sha256Of(sourceCache);
    if (actual !== source.sha256) {
      add("third_party/pi/.cache", 1, `cached source archive SHA-256 mismatch: ${actual}`);
    }
  }
}

export async function checkPiSidecar(rootDir) {
  const findings = [];
  const add = (file, line, message) => findings.push({ rule: "pi-sidecar", file, line, message });
  const isRepositoryRoot = path.resolve(rootDir) === REPOSITORY_ROOT;
  const hasPi = await exists(path.join(rootDir, "third_party/pi"));
  const hasPstack = await exists(path.join(rootDir, "third_party/pstack"));

  if (!isRepositoryRoot && !hasPi && !hasPstack) {
    return {
      status: "reserved",
      severity: "error",
      findings,
      note: "third_party/pi and third_party/pstack are not part of this tree",
    };
  }

  if (isRepositoryRoot || hasPi) await checkPiDir(rootDir, add);
  if (isRepositoryRoot || hasPstack) {
    const pstack = await verifyPstackBundle(rootDir);
    for (const finding of pstack.findings) add(finding.file, 1, finding.message);
  }

  return { status: "active", severity: "error", findings };
}
