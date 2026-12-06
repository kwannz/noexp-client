/**
 * 职责：静态检查 #23（版本锁定 `0.1.0` 一致性、禁止按开发阶段命名生产源码文件、以及 `AGENTS.md` 根散文预算上限）。
 * 边界与依赖：依赖 `scripts/check-snapshot.mjs` 与 `node:path`，被 `scripts/check.mjs` 调用。
 * 核心不变量/约束：缺失清单或根指令文件（如精简测试夹具）不误报；存在的每个清单必须锁定 `0.1.0` 且互相一致；迁移目录 `crates/store/src/migrations/` 豁免版本号文件前缀；`AGENTS.md` 须严格控制在 `<= 30 行 && <= 3500 字节`。
 */

import path from "node:path";
import { createRepoSnapshot } from "./check-snapshot.mjs";

const RULE = "repo-hygiene";
export const LOCKED_APP_VERSION = "0.1.0";
export const AGENTS_MD_MAX_LINES = 30;
export const AGENTS_MD_MAX_BYTES = 3500;

const STAGE_NAME_RE = /^(?:stage\d+|round\d+|v\d+_|goal_)/i;
const CODE_EXTS = new Set([".rs", ".ts", ".tsx", ".js", ".mjs"]);

function countLines(text) {
  if (!text) return 0;
  const lines = text.split("\n");
  return text.endsWith("\n") ? lines.length - 1 : lines.length;
}

function readWorkspaceCargoVersion(cargoTomlText) {
  const lines = cargoTomlText.split("\n");
  let inWorkspacePkg = false;
  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = lines[i].trim();
    if (trimmed.startsWith("[")) {
      inWorkspacePkg = trimmed === "[workspace.package]";
      continue;
    }
    if (!inWorkspacePkg) continue;
    const m = /^version\s*=\s*"([^"]+)"/.exec(trimmed);
    if (m) return { version: m[1], line: i + 1 };
  }
  return null;
}

/**
 * 23. Version-lock (`0.1.0`) consistency, stage-naming ban, and `AGENTS.md` root-prose budget [ENFORCED].
 */
export async function checkRepoHygiene(rootDir, snapshot = null) {
  const snap = snapshot ?? (await createRepoSnapshot(rootDir));
  const findings = [];

  // (a) Version lock consistency across package.json, root Cargo.toml [workspace.package], and tauri.conf.json.
  if (snap.hasFile("package.json")) {
    try {
      const pkg = JSON.parse(snap.readText("package.json") ?? "{}");
      if (typeof pkg.version === "string" && pkg.version !== LOCKED_APP_VERSION) {
        findings.push({
          rule: RULE,
          file: "package.json",
          line: 1,
          message: `package.json version is "${pkg.version}", expected locked version "${LOCKED_APP_VERSION}" (AGENTS.md)`,
        });
      }
    } catch (err) {
      findings.push({
        rule: RULE,
        file: "package.json",
        line: 1,
        message: `cannot parse package.json to verify version lock: ${err.message}`,
      });
    }
  }

  if (snap.hasFile("Cargo.toml")) {
    const cargoText = snap.readText("Cargo.toml") ?? "";
    const wsVer = readWorkspaceCargoVersion(cargoText);
    if (wsVer && wsVer.version !== LOCKED_APP_VERSION) {
      findings.push({
        rule: RULE,
        file: "Cargo.toml",
        line: wsVer.line,
        message: `[workspace.package].version is "${wsVer.version}", expected locked version "${LOCKED_APP_VERSION}" (AGENTS.md)`,
      });
    }
  }

  const tauriConf = "crates/desktop/tauri.conf.json";
  if (snap.hasFile(tauriConf)) {
    try {
      const conf = JSON.parse(snap.readText(tauriConf) ?? "{}");
      if (typeof conf.version === "string" && conf.version !== LOCKED_APP_VERSION) {
        findings.push({
          rule: RULE,
          file: tauriConf,
          line: 1,
          message: `${tauriConf} version is "${conf.version}", expected locked version "${LOCKED_APP_VERSION}" (AGENTS.md)`,
        });
      }
    } catch (err) {
      findings.push({
        rule: RULE,
        file: tauriConf,
        line: 1,
        message: `cannot parse ${tauriConf} to verify version lock: ${err.message}`,
      });
    }
  }

  // (b) Stage/round-based filenames forbidden in production crates/*/src/ and src/.
  for (const relPath of snap.filesUnder("src/", CODE_EXTS)) {
    const base = path.basename(relPath);
    if (STAGE_NAME_RE.test(base)) {
      findings.push({
        rule: RULE,
        file: relPath,
        line: 1,
        message: `stage/round-named file '${base}' is forbidden in production src/; name files by domain responsibility`,
      });
    }
  }

  for (const relPath of snap.filesUnder("crates/", CODE_EXTS)) {
    const parts = relPath.split("/");
    if (parts.length < 4 || parts[2] !== "src") continue;
    if (relPath.startsWith("crates/store/src/migrations/")) continue;
    if (parts.slice(3).includes("tests")) continue;
    const base = path.basename(relPath);
    if (STAGE_NAME_RE.test(base)) {
      findings.push({
        rule: RULE,
        file: relPath,
        line: 1,
        message: `stage/round-named file '${base}' is forbidden in production crates/*/src/; name files by domain responsibility`,
      });
    }
  }

  // (c) Root-prose budget: AGENTS.md must stay <= 30 lines and <= 3500 bytes so mechanical rules live in scripts/check*.mjs.
  if (snap.hasFile("AGENTS.md")) {
    const agentsText = snap.readText("AGENTS.md") ?? "";
    const lineCount = countLines(agentsText);
    const byteCount = Buffer.byteLength(agentsText, "utf8");
    if (lineCount > AGENTS_MD_MAX_LINES) {
      findings.push({
        rule: RULE,
        file: "AGENTS.md",
        line: AGENTS_MD_MAX_LINES + 1,
        message: `AGENTS.md has ${lineCount} lines (limit ${AGENTS_MD_MAX_LINES}); enforce mechanical rules in scripts/check*.mjs instead of root prose`,
      });
    }
    if (byteCount > AGENTS_MD_MAX_BYTES) {
      findings.push({
        rule: RULE,
        file: "AGENTS.md",
        line: 1,
        message: `AGENTS.md is ${byteCount} bytes (limit ${AGENTS_MD_MAX_BYTES}); enforce mechanical rules in scripts/check*.mjs instead of root prose`,
      });
    }
  }

  return { status: "active", severity: "error", findings };
}
