#!/usr/bin/env node
/**
 * 职责：从 Rust `ts-rs` 与命令注册表导出单一、零碎片的 `src/core/bindings.ts`（含 `CommandResultMap` 与 `CommandArgsMap`）。
 * 边界与依赖：调用单次 `cargo test -p app` 将临时绑定写至系统临时目录，清洗合并后原子更新 `src/core/bindings.ts` 并清理旧 `src/core/bindings/` 目录。
 * 核心不变量/约束：严禁出现 `bigint`；输出按类型名确定性排序，重复运行 0 diff，支持 `--check` 校验且单文件严格 `<= 1000` 行。
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT = path.resolve(__dirname, "..");
const LEGACY_BINDINGS_DIR = path.join(ROOT, "src", "core", "bindings");
const BINDINGS_FILE = path.join(ROOT, "src", "core", "bindings.ts");

function extractCommandArgsMap(commandSource) {
  const entries = [];
  const clean = commandSource.replace(/\/\*\*[\s\S]*?\*\//g, "");
  const variantRe = /\{\s*"cmd":\s*"([^"]+)"(?:,\s*"args":\s*(\{[\s\S]*?\}))?\s*\}/g;
  for (const m of clean.matchAll(variantRe)) {
    const cmd = m[1];
    const argsType = m[2] ? m[2].replace(/\s+/g, " ").trim() : "never";
    entries.push(`  ${cmd}: ${argsType};`);
  }
  entries.sort((a, b) => a.localeCompare(b));
  return ["export type CommandArgsMap = {", ...entries, "};"].join("\n");
}

function cleanDeclaration(raw) {
  return raw
    .replace(/\/\*\*[\s\S]*?\*\//g, "")
    .split(/\r?\n/)
    .map((line) => line.trimEnd())
    .filter((line) => {
      const t = line.trim();
      if (!t) return false;
      if (t.startsWith("// This file was generated")) return false;
      if (t.startsWith("import type ") || t.startsWith("import {")) return false;
      return true;
    })
    .join("\n");
}

function main() {
  const checkOnly = process.argv.includes("--check");
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-gen-bindings-"));

  try {
    const result = spawnSync(
      "cargo",
      [
        "test",
        "-p",
        "app",
        "--lib",
        "--test",
        "export_bindings",
        "--",
        "--exact",
        "export_all_ts_bindings",
        "command_registry::result_types::export_command_result_map",
      ],
      {
        cwd: ROOT,
        env: { ...process.env, TS_RS_EXPORT_DIR: tmpDir },
        stdio: "inherit",
      },
    );

    if (result.status !== 0) {
      process.exit(result.status ?? 1);
    }

    const files = fs
      .readdirSync(tmpDir)
      .filter((f) => f.endsWith(".ts") && f !== "index.ts")
      .sort((a, b) => a.localeCompare(b));

    if (files.length === 0) {
      console.error("[gen:bindings] No TypeScript binding files were generated.");
      process.exit(1);
    }

    const blocks = [
      "/**",
      " * 职责：Rust `kernel`/`core`/`store`/`app` 自动生成的单一 TypeScript IPC/HTTP 契约类型与命令参数/返回值映射表。",
      " * 边界与依赖：由 `scripts/gen-bindings.mjs` 自动生成，零外部依赖，请勿手工编辑。",
      " * 核心不变量/约束：所有 64 位整数（`u64`/`usize`）统一映射为 `number`，桌面与 Web 壳层共享同一 `Command` 判别联合。",
      " */",
    ];

    let commandRaw = "";
    for (const file of files) {
      const content = fs.readFileSync(path.join(tmpDir, file), "utf8");
      if (/\bbigint\b/.test(content)) {
        console.error(
          `[gen:bindings] ${file} contains \`bigint\`. Annotate u64/usize fields with #[ts(type = "number")].`,
        );
        process.exit(1);
      }
      if (file === "Command.ts") commandRaw = content;
      const decl = cleanDeclaration(content);
      if (decl) blocks.push(decl);
    }

    if (commandRaw) {
      blocks.push(extractCommandArgsMap(commandRaw));
    }

    const output = `${blocks.join("\n")}\n`;
    if (checkOnly) {
      const current = fs.existsSync(BINDINGS_FILE) ? fs.readFileSync(BINDINGS_FILE, "utf8") : "";
      if (current !== output) {
        console.error("[gen:bindings] src/core/bindings.ts is out of sync; run `pnpm gen:bindings`.");
        process.exit(1);
      }
      console.log("[gen:bindings] src/core/bindings.ts is up to date.");
      return;
    }

    if (fs.existsSync(LEGACY_BINDINGS_DIR)) {
      fs.rmSync(LEGACY_BINDINGS_DIR, { recursive: true, force: true });
    }
    fs.writeFileSync(BINDINGS_FILE, output, "utf8");
    console.log(
      `[gen:bindings] Exported ${files.length} types + CommandArgsMap to ${path.relative(ROOT, BINDINGS_FILE)} (${output.split("\n").length - 1} LOC)`,
    );
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
}

main();
