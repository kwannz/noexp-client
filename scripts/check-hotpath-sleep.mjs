/**
 * 职责：静态检查 #12（Card 3 / M13 #6），禁止 Send -> gateway 热路径文件中出现任何人为 sleep/defer 调用。
 * 边界与依赖：优先读取共享 `RepoSnapshot`，无快照时回退到直接读盘（兼容单测直调）。
 * 核心不变量/约束：仅检查生产代码行（剔除 `#[cfg(test)]` 与注释），全部 4 类禁用模式零放宽。
 */

import { readFile, stat } from "node:fs/promises";
import path from "node:path";

export const SEND_HOTPATH_FILES = [
  "crates/core/src/run/prepare.rs",
  "crates/core/src/run/runner.rs",
  "crates/core/src/run/agent_loop.rs",
  "crates/core/src/run/turn_loop.rs",
  "crates/core/src/run/context_gather.rs",
  "crates/core/src/run/memory_recall.rs",
  "crates/core/src/run/workspace_hooks.rs",
  "crates/core/src/prompt/compiler.rs",
  "crates/core/src/prompt/project_context.rs",
];

const FORBIDDEN_PATTERNS = [
  { name: "tokio::time::sleep", re: /\btokio::time::sleep(?:_until)?\s*\(/ },
  { name: "std::thread::sleep", re: /\bstd::thread::sleep\s*\(/ },
  { name: "time::sleep", re: /\btime::sleep(?:_until)?\s*\(/ },
  { name: "use ...::sleep", re: /\buse\s+(?:::)?(?:tokio::time|std::thread)(?:::\{[^}]*\bsleep(?:_until)?\b|::sleep(?:_until)?\b)/ },
  { name: "sleep()", re: /(?<![.\w])sleep(?:_until)?\s*\(/ },
  { name: "SPAWN_START_DEFER_MS", re: /\bSPAWN_START_DEFER_MS\b/ },
];

async function fileExists(p) {
  try {
    const st = await stat(p);
    return st.isFile();
  } catch {
    return false;
  }
}

export async function checkHotpathSleep(rootDir, stripRustTestModules, snapshot) {
  const findings = [];

  for (const relPath of SEND_HOTPATH_FILES) {
    let lines;
    if (snapshot) {
      if (!snapshot.hasFile(relPath)) continue;
      lines = stripRustTestModules
        ? snapshot.rustStrippedLines(relPath, stripRustTestModules)
        : (snapshot.readText(relPath) ?? "").split("\n");
    } else {
      const full = path.join(rootDir, relPath);
      if (!(await fileExists(full))) continue;
      const raw = await readFile(full, "utf8");
      lines = stripRustTestModules ? stripRustTestModules(raw) : raw.split("\n");
    }

    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("//")) continue;
      const codeOnly = line.replace(/\/\/.*$/, "");
      for (const pat of FORBIDDEN_PATTERNS) {
        if (pat.re.test(codeOnly)) {
          findings.push({
            rule: "hotpath-sleep",
            file: relPath,
            line: i + 1,
            message: `forbidden sleep/defer '${pat.name}' on Send -> gateway hot path (Card 3 / M13 #6)`,
          });
        }
      }
    }
  }

  return { status: "active", severity: "error", findings };
}
