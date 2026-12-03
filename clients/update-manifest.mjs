// Validate the signed release directory on disk. Publication is a separate operation.
import { execFileSync, spawnSync } from "node:child_process";
import { createHash, createPublicKey, randomUUID, verify } from "node:crypto";
import { closeSync, lstatSync, openSync, readFileSync, readdirSync, readSync, renameSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { requireUpdatePublicKey } from "./signing.mjs";

const requireThat = (valid, message) => { if (!valid) throw new Error(message); };
const requiredTargets = [
  "darwin-aarch64", "darwin-x86_64", "windows-x86_64-nsis", "windows-x86_64-msi",
  "linux-aarch64-deb", "linux-x86_64-deb", "linux-aarch64-appimage", "linux-x86_64-appimage",
];
const osKinds = { linux: ["deb", "appimage"], macos: ["app"], windows: ["nsis", "msi"] };
const archNames = { arm64: "aarch64", aarch64: "aarch64", amd64: "x86_64", x64: "x86_64", x86_64: "x86_64" };
const installerNames = {
  deb: { aarch64: "arm64", x86_64: "amd64", suffix: ".deb" },
  appimage: { aarch64: "aarch64", x86_64: "amd64", suffix: ".AppImage" },
  nsis: { aarch64: "arm64", x86_64: "x64", suffix: "-setup.exe" },
  msi: { aarch64: "arm64", x86_64: "x64", suffix: ".msi" },
};
const kindOf = name => {
  if (name.endsWith(".app.tar.gz")) return "app";
  return Object.keys(installerNames).find(kind => name.endsWith(installerNames[kind].suffix));
};
const matches = (a, b) => Buffer.from(a).equals(Buffer.from(b));

export function fixBaseUrl(value) {
  requireThat(typeof value === "string" && /^https:\/\/[^/]/i.test(value) && !/[\s\\?#]/.test(value), "Expected an absolute HTTPS directory URL.");
  const url = new URL(value);
  requireThat(!url.username && !url.password, "HTTPS release directory cannot include credentials.");
  if (!url.pathname.endsWith("/")) url.pathname += "/";
  return url;
}

function decodeBase64(value) {
  const bytes = Buffer.from(value, "base64");
  requireThat(bytes.length && bytes.toString("base64") === value, "Invalid base64 signature or public key.");
  return bytes;
}

export function signedVersion(file, signature, publicKey) {
  const [, publicPacket] = decodeBase64(publicKey).toString().trimEnd().split(/\r?\n/);
  const key = decodeBase64(publicPacket);
  const [, signedPacket, comment, globalPacket] = decodeBase64(signature).toString().trimEnd().split(/\r?\n/);
  const signed = decodeBase64(signedPacket);
  requireThat(key.length === 42 && key.toString("ascii", 0, 2) === "Ed" && signed.length === 74 &&
    signed.toString("ascii", 0, 2) === "ED" && matches(key.subarray(2, 10), signed.subarray(2, 10)), "Unexpected signature algorithm or signing key.");
  requireThat(comment?.startsWith("trusted comment: "), "Missing signature trusted comment.");
  const trusted = comment.slice("trusted comment: ".length);
  const verifier = createPublicKey({ key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), key.subarray(10)]), format: "der", type: "spki" });
  const detached = signed.subarray(10);
  requireThat(verify(null, Buffer.concat([detached, Buffer.from(trusted)]), verifier, decodeBase64(globalPacket)), "Invalid signature on trusted comment.");
  const digest = createHash("blake2b512");
  const fd = openSync(file, "r");
  try {
    const block = Buffer.allocUnsafe(1024 * 1024);
    for (let n; (n = readSync(fd, block)) > 0;) digest.update(block.subarray(0, n));
  } finally { closeSync(fd); }
  requireThat(verify(null, digest.digest(), verifier, detached), "Invalid signature on artifact.");
  const [, filename, version] = /^timestamp:\d+\tfile:([^\t\n]+)(?:\tversion:([^\t\n]+))?$/.exec(trusted) ?? [];
  requireThat(filename === path.basename(file), "Signed filename does not match artifact.");
  const semver = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][A-Za-z0-9-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][A-Za-z0-9-]*))*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;
  requireThat(version && semver.test(version), "Missing or invalid signed app version.");
  return version;
}

function command(program, args, input) {
  return execFileSync(program, args, { input, env: { ...process.env, LC_ALL: "C" }, maxBuffer: 256 * 1024 * 1024, stdio: ["pipe", "pipe", "pipe"] });
}

let sevenZip;
function extract7z(format, file, member) {
  sevenZip ??= ["7zz", "7z", ...(process.env.ProgramFiles ? [path.join(process.env.ProgramFiles, "7-Zip", "7z.exe")] : [])]
    .find(exe => spawnSync(exe, ["i"], { stdio: "ignore" }).status === 0);
  requireThat(sevenZip, "7-Zip is required to inspect Debian and NSIS payloads (7z or 7zz).");
  return command(sevenZip, ["x", "-so", "-t" + format, "--", file, member]);
}

function elfArch(header) {
  requireThat(header.subarray(0, 6).equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46, 2, 1])), "Expected ELF64 little-endian executable.");
  return { 62: "x86_64", 183: "aarch64" }[header.readUInt16LE(18)];
}

function header(file, size) {
  const fd = openSync(file, "r");
  try {
    const bytes = Buffer.alloc(size);
    requireThat(readSync(fd, bytes) === size, "Truncated installer.");
    return bytes;
  } finally { closeSync(fd); }
}

function architectures(kind, file, version) {
  if (kind === "appimage") {
    const bytes = header(file, 64);
    requireThat(matches(bytes.subarray(8, 11), [65, 73, 2]), "Expected a type 2 AppImage.");
    return [elfArch(bytes)];
  }
  if (kind === "deb") {
    const control = command("tar", ["-xzOf", "-", "control"], extract7z("Ar", file, "control.tar.gz")).toString();
    requireThat(/^Package: noexp$/m.test(control) && /^Version: (\S+)$/m.exec(control)?.[1] === version, "Debian package or version mismatch.");
    const cpu = archNames[/^Architecture: (\S+)$/m.exec(control)?.[1]];
    const binary = command("tar", ["-xzOf", "-", "usr/bin/desktop"], extract7z("Ar", file, "data.tar.gz"));
    requireThat(cpu && elfArch(binary) === cpu, "Debian metadata does not match executable architecture.");
    return [cpu];
  }
  if (kind === "msi") {
    // SummaryInformation PID_TEMPLATE records the installer platform independently of its filename.
    const metadata = command("msiinfo", ["suminfo", file]).toString();
    const properties = command("msiinfo", ["export", file, "Property"]).toString().replaceAll("\r", "");
    const arch = /^Template:\s*(x64|Arm64);/im.exec(metadata)?.[1]?.toLowerCase();
    requireThat(/^ProductName\tnoexp$/m.test(properties) && /^ProductVersion\t([^\n]+)$/m.exec(properties)?.[1] === version, "MSI product or version mismatch.");
    return [archNames[arch]];
  }
  if (kind === "nsis") {
    // NSIS uses an x86 installer stub even for x64/ARM64 applications.
    const exe = extract7z("Nsis", file, "desktop.exe");
    requireThat(exe.toString("ascii", 0, 2) === "MZ", "Missing NSIS desktop.exe payload.");
    const pe = exe.readUInt32LE(0x3c);
    requireThat(exe.toString("ascii", pe, pe + 4) === "PE\0\0", "Invalid NSIS executable.");
    return [{ 0x8664: "x86_64", 0xaa64: "aarch64" }[exe.readUInt16LE(pe + 4)]];
  }
  const list = command("tar", ["-tzf", file]).toString().split(/\r?\n/);
  const entry = suffix => {
    const found = list.filter(name => name.replace(/^\.\//, "") === "noexp.app/Contents/" + suffix);
    requireThat(found.length === 1, "Invalid macOS updater archive member: " + suffix);
    return command("tar", ["-xzOf", file, found[0]]);
  };
  const plist = entry("Info.plist").toString();
  requireThat(/<key>CFBundleIdentifier<\/key>\s*<string>ai\.noexp\.workspace<\/string>/.test(plist) &&
    /<key>CFBundleShortVersionString<\/key>\s*<string>([^<]+)<\/string>/.exec(plist)?.[1] === version, "macOS bundle identifier or version mismatch.");
  const bin = entry("MacOS/desktop");
  const magic = bin.readUInt32BE(0);
  requireThat((magic === 0xcafebabe || magic === 0xcafebabf) && bin.readUInt32BE(4) === 2, "Expected a universal macOS updater containing two CPU slices.");
  const stride = magic === 0xcafebabe ? 20 : 32;
  return [8, 8 + stride].map(offset => ({ 0x01000007: "x86_64", 0x0100000c: "aarch64" })[bin.readUInt32BE(offset)]);
}

export function releaseTargets(os, kind, arches) {
  requireThat(osKinds[os]?.includes(kind), "Installer belongs to a different platform.");
  requireThat(arches.every(arch => arch === "x86_64" || arch === "aarch64"), "Unsupported installer architecture.");
  if (os === "macos") requireThat(new Set(arches).size === 2, "macOS updater must contain both architectures.");
  return arches.map(arch => os === "macos" ? "darwin-" + arch : os + "-" + arch + "-" + kind);
}

/**
 * Download address of one signed package. A GitHub Release holds its assets in one flat list, so
 * `flat` links the file name alone; a static host keeps the per-platform build folders.
 */
export function assetUrl(base, rel, flat) {
  return new URL((flat ? rel.slice(-1) : rel).map(encodeURIComponent).join("/"), base).href;
}

export function generateManifest(dir, base, publicKey, expectedVersion, flat = false) {
  const assetNames = new Set();
  const platforms = {};
  let version;
  for (const os of Object.keys(osKinds)) {
    const root = path.join(dir, os);
    requireThat(lstatSync(root).isDirectory(), "Invalid release directory for " + os);
    const entries = readdirSync(root, { recursive: true, withFileTypes: true });
    for (const entry of entries) {
      const name = entry.name.replace(/\.sig$/, "");
      const kind = kindOf(name);
      if (!kind || entry.isDirectory()) continue;
      requireThat(entry.isFile(), "Unexpected linked release artifact: " + name);
      const file = path.join(entry.parentPath, name);
      if (entry.name.endsWith(".sig")) {
        requireThat(lstatSync(file, { throwIfNoEntry: false })?.isFile(), "Orphan signature: " + entry.name);
        continue;
      }
      requireThat(lstatSync(file + ".sig", { throwIfNoEntry: false })?.isFile(), "Missing regular signature for " + name);
      const signature = readFileSync(file + ".sig", "utf8").trim();
      const actual = signedVersion(file, signature, publicKey);
      requireThat(!version || version === actual, "Mixed signed release versions.");
      requireThat(!expectedVersion || expectedVersion === actual, "Signed version differs from requested release version.");
      version = actual;
      const arches = architectures(kind, file, version);
      const targets = releaseTargets(os, kind, arches);
      const rel = path.relative(dir, file).split(path.sep);
      for (const folder of rel.slice(1, -1)) {
        if (archNames[folder]) requireThat(arches.includes(archNames[folder]), "Release directory has the wrong architecture for " + name);
      }
      if (kind !== "app") {
        const format = installerNames[kind];
        const prefix = "noexp_" + version + "_" + format[arches[0]];
        const valid = kind === "msi"
          ? name.startsWith(prefix + "_") && /^[a-z]{2,3}(?:-[A-Za-z]+)?\.msi$/.test(name.slice(prefix.length + 1))
          : name === prefix + format.suffix;
        requireThat(valid, "Installer filename has the wrong version or architecture: " + name);
      }
      if (flat) {
        requireThat(!assetNames.has(name), "Duplicate release asset name: " + name);
        assetNames.add(name);
      }
      for (const key of targets) {
        requireThat(!platforms[key], "Duplicate updater target: " + key);
        platforms[key] = { url: assetUrl(base, rel, flat), signature };
      }
    }
  }
  const missing = requiredTargets.filter(key => !platforms[key]);
  requireThat(!missing.length, "Missing signed updater targets: " + missing.join(", "));
  return { version, platforms };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const { values } = parseArgs({ options: { dir: { type: "string" }, "base-url": { type: "string" }, version: { type: "string" }, flat: { type: "boolean" } } });
    const url = fixBaseUrl(values["base-url"]);
    requireThat(values.dir, "Supply --dir with the signed release directory.");
    const pubkey = requireUpdatePublicKey(process.env);
    const dir = path.resolve(values.dir);
    const manifest = generateManifest(dir, url, pubkey, values.version, values.flat === true);
    const tmp = path.join(dir, ".latest-" + randomUUID() + ".tmp");
    try {
      writeFileSync(tmp, JSON.stringify(manifest, null, 2) + "\n", { flag: "wx" });
      renameSync(tmp, path.join(dir, "latest.json"));
    } finally { rmSync(tmp, { force: true }); }
    process.stdout.write("Verified " + Object.keys(manifest.platforms).length + " updater targets for " + manifest.version + ". Wrote latest.json.\n");
  } catch (error) {
    process.stderr.write(error.message + "\n");
    process.exitCode = 1;
  }
}
