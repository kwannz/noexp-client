import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { spawnSync } from "node:child_process";

const rootDir = path.resolve(".");

const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const ICNS_MAGIC = Buffer.from("icns", "ascii");
const ICO_MAGIC = Buffer.from([0x00, 0x00, 0x01, 0x00]);

test("[A-11] package.json, tauri.conf.json, three-platform icons (PNG/ICNS/ICO), and release CI workflow are valid", async () => {
  const pkg = JSON.parse(
    await readFile(path.join(rootDir, "package.json"), "utf8"),
  );
  assert.equal(pkg.name, "noexp", "package.json name must be noexp");
  assert.equal(
    typeof pkg.devDependencies?.["@tauri-apps/cli"],
    "string",
    "package.json devDependencies must include @tauri-apps/cli",
  );
  assert.match(pkg.devDependencies["@tauri-apps/cli"], /^\^?2\./);
  assert.equal(typeof pkg.scripts?.tauri, "string", "scripts.tauri required");
  assert.equal(
    typeof pkg.scripts?.["tauri:dev"],
    "string",
    "scripts.tauri:dev required",
  );
  assert.equal(
    typeof pkg.scripts?.["tauri:build"],
    "string",
    "scripts.tauri:build required",
  );


  const tauriConf = JSON.parse(
    await readFile(
      path.join(rootDir, "crates/desktop/tauri.conf.json"),
      "utf8",
    ),
  );
  assert.equal(tauriConf.productName, "noexp");
  assert.equal(tauriConf.build?.beforeBuildCommand, "pnpm build");
  assert.equal(tauriConf.build?.beforeDevCommand, "pnpm dev");
  assert.equal(tauriConf.build?.frontendDist, "../../dist");
  assert.equal(tauriConf.bundle?.active, true);
  assert.equal(tauriConf.bundle?.targets, "all");

  const expectedIcons = [
    "icons/32x32.png",
    "icons/128x128.png",
    "icons/128x128@2x.png",
    "icons/icon.icns",
    "icons/icon.ico",
    "icons/icon.png",
  ];
  for (const rel of expectedIcons) {
    assert.ok(
      Array.isArray(tauriConf.bundle?.icon) &&
        tauriConf.bundle.icon.includes(rel),
      `tauri.conf.json bundle.icon must include ${rel}`,
    );
  }

  // Validate PNG magic bytes & exact IHDR dimensions
  const pngSpecs = [
    ["32x32.png", 32, 32],
    ["128x128.png", 128, 128],
    ["128x128@2x.png", 256, 256],
    ["icon.png", 512, 512],
  ];
  for (const [file, expW, expH] of pngSpecs) {
    const buf = await readFile(path.join(rootDir, "crates/desktop/icons", file));
    assert.ok(buf.length > 24, `${file} must be non-empty PNG`);
    assert.deepEqual(
      buf.subarray(0, 8),
      PNG_MAGIC,
      `${file} must start with PNG magic header`,
    );
    assert.equal(buf.subarray(12, 16).toString("ascii"), "IHDR");
    assert.equal(buf.readUInt32BE(16), expW, `${file} width must be ${expW}`);
    assert.equal(buf.readUInt32BE(20), expH, `${file} height must be ${expH}`);
    assert.equal(buf[24], 8, `${file} bit depth must be 8-bit`);
    assert.equal(
      buf[25],
      6,
      `${file} colorType must be 6 (RGBA) as required by tauri-build`,
    );
  }

  // Validate macOS ICNS magic bytes and declared file length
  const icnsBuf = await readFile(
    path.join(rootDir, "crates/desktop/icons/icon.icns"),
  );
  assert.deepEqual(
    icnsBuf.subarray(0, 4),
    ICNS_MAGIC,
    "icon.icns must start with 'icns' magic header",
  );
  assert.equal(
    icnsBuf.readUInt32BE(4),
    icnsBuf.length,
    "icon.icns declared length must equal file size",
  );

  // Validate Windows ICO magic bytes and image directory count
  const icoBuf = await readFile(
    path.join(rootDir, "crates/desktop/icons/icon.ico"),
  );
  assert.deepEqual(
    icoBuf.subarray(0, 4),
    ICO_MAGIC,
    "icon.ico must start with Windows ICO magic 00 00 01 00",
  );
  const icoCount = icoBuf.readUInt16LE(4);
  assert.ok(icoCount >= 3, `icon.ico must embed multiple sizes (got ${icoCount})`);

  // Validate three-platform GitHub Actions release workflow
  const releaseYml = await readFile(
    path.join(rootDir, ".github/workflows/release.yml"),
    "utf8",
  );
  assert.match(releaseYml, /macos-latest/);
  assert.match(releaseYml, /ubuntu-22\.04/);
  assert.match(releaseYml, /windows-latest/);
  assert.match(releaseYml, /pnpm tauri:build/);
  assert.match(releaseYml, /APPIMAGE_EXTRACT_AND_RUN/);
  assert.match(releaseYml, /libayatana-appindicator3-dev/);
  assert.doesNotMatch(
    releaseYml,
    /\blibappindicator3-dev\b/,
    "release.yml must not install conflicting libappindicator3-dev alongside libayatana-appindicator3-dev",
  );
  assert.match(releaseYml, /smoke/i);
  assert.match(releaseYml, /upload-artifact/);
});

test("[A-10] README.md documents all package.json commands and troubleshooting, and docs/glossary.md covers all 28 terms & 15 error prefixes", async () => {
  const [pkgRaw, readme, glossary] = await Promise.all([
    readFile(path.join(rootDir, "package.json"), "utf8"),
    readFile(path.join(rootDir, "README.md"), "utf8"),
    readFile(path.join(rootDir, "docs/glossary.md"), "utf8"),
  ]);

  const pkg = JSON.parse(pkgRaw);
  const scripts = Object.keys(pkg.scripts ?? {});
  assert.ok(scripts.length >= 10, "package.json should expose all workspace scripts");
  for (const scriptName of scripts) {
    assert.ok(
      readme.includes(`pnpm ${scriptName}`),
      `README.md must document 'pnpm ${scriptName}' from package.json`,
    );
  }
  const builtinPnpmCommands = new Set(["install", "exec", "run", "dlx"]);
  for (const match of readme.matchAll(/`pnpm ([a-zA-Z0-9:_-]+)(?:\s[^`]*)?`/g)) {
    const cmd = match[1];
    if (builtinPnpmCommands.has(cmd)) continue;
    assert.ok(
      scripts.includes(cmd),
      `README.md references 'pnpm ${cmd}', which must exist in package.json scripts`,
    );
  }

  // README must cover both shells, 8 crates, key capabilities, and §7.5 troubleshooting
  for (const required of [
    "cargo run -p server",
    "pnpm tauri:dev",
    "pnpm tauri:build",
    "crates/kernel",
    "crates/store",
    "crates/net",
    "crates/drivers",
    "crates/core",
    "crates/app",
    "crates/desktop",
    "crates/server",
    "ego lite",
    "OpenSSH",
    "Memory Palace",
    "MCP",
    "docs/glossary.md",
    "diagnose",
  ]) {
    assert.ok(
      readme.includes(required),
      `README.md must cover '${required}'`,
    );
  }

  assert.ok(
    readme.includes("libayatana-appindicator3-dev"),
    "README.md must list libayatana-appindicator3-dev for Ubuntu/Debian builds",
  );
  assert.doesNotMatch(
    readme,
    /\blibappindicator3-dev\b/,
    "README.md must not list conflicting libappindicator3-dev alongside libayatana-appindicator3-dev",
  );

  // Verify docs/glossary.md covers all 28 canonical concepts from repair-plan.md Section 3
  const expectedGlossaryCodes = [
    "noexp",
    "Run",
    "Turn",
    "Attempt",
    "Step",
    "Outcome",
    "Agent",
    "delegate",
    "Tool",
    "Plugin",
    "Guard",
    "Ask",
    "Gateway",
    "Skill",
    "StoredOutput",
    "BrowserSpace",
    "BrowserPage",
    "Conversation",
    "Message",
    "Branch",
    "excluded",
    "Artifact",
    "Palace",
    "room",
    "Memory",
    "ContextBudget",
    "compaction",
    "Notice",
  ];
  assert.equal(expectedGlossaryCodes.length, 28);
  for (const codeName of expectedGlossaryCodes) {
    assert.ok(
      glossary.includes(`\`${codeName}\``),
      `docs/glossary.md must include canonical code name \`${codeName}\``,
    );
  }
  assert.ok(glossary.includes("ego lite"), "docs/glossary.md must mention ego lite");

  // Verify docs/glossary.md covers all 15 error code prefixes from Section 7.1
  const expectedErrorPrefixes = [
    "STO",
    "NET",
    "BRW",
    "SSH",
    "PLG",
    "RUN",
    "PRM",
    "MEM",
    "GRD",
    "TOL",
    "APP",
    "SRV",
    "IPC",
    "UI",
    "CTX",
  ];
  assert.equal(expectedErrorPrefixes.length, 15);
  for (const prefix of expectedErrorPrefixes) {
    assert.ok(
      glossary.includes(`\`${prefix}\``),
      `docs/glossary.md must include error prefix \`${prefix}\``,
    );
  }
});

const hostClient = { darwin: "macos", win32: "windows", linux: "linux" }[process.platform];

test("[A-11] the host's platform entry opens the real Tauri build and dev commands", () => {
  for (const action of ["build", "dev"]) {
    const result = spawnSync(`pnpm tauri:${action} --client ${hostClient} --help`, {
      cwd: rootDir, encoding: "utf8", shell: true,
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /--config <CONFIG>/);
    assert.match(result.stdout, /--target <TARGET>/);
  }
});

test("[A-11] selecting another native platform fails before beginning a host build", () => {
  const otherClient = hostClient === "windows" ? "macos" : "windows";
  const result = spawnSync(`pnpm tauri:build --client ${otherClient} --help`, {
    cwd: rootDir, encoding: "utf8", shell: true,
  });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, new RegExp(`Requested ${otherClient} client.*${hostClient}`));
});
