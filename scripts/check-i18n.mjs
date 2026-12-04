/**
 * 职责：静态检查 #16（HOTSPOT-I18N-01），校验紧凑三语 UI 词典的语种完备性、占位符一致性、命名空间归属与合并完整性。
 * 边界与依赖：仅依赖 Node 标准库与 `typescript` 编译器，被 `scripts/check.mjs` 与 `tests/i18n-catalog.test.mjs` 调用。
 * 核心不变量/约束：保持 `checkI18nCatalog(rootDir, snapshot)` 导出签名 100% 兼容；任一语种缺失、空白、占位符漂移、命名空间越界或漏合并均阻断报错。
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import ts from "typescript";

const CATALOG_DIR = "src/core/i18n/catalog";
const LOCALES = ["en", "zhCN", "zhTW"];
const NON_CATALOG_FILES = new Set(["index.ts", "types.ts"]);
const DOMAIN_NAMESPACES = new Map([
  ["common", new Set(["account", "app", "auth", "common", "effort", "lan", "lang", "models", "nav", "phase", "staleBuild", "time", "toast", "update"])],
  ["chat", new Set(["artifact", "chat", "composer", "composerSkill", "delegate", "fanout", "grounding", "group", "m6", "queue", "reasoning", "side", "starter", "usage"])],
  ["workspace", new Set(["env", "files", "home", "layout", "review", "sidebar", "sidebarTags", "split", "ssh", "terminal", "workspace", "worktreeCleanup"])],
  ["tools", new Set(["browser", "computer", "memory", "narration", "plugins", "schedules", "skills", "slides", "studio", "tasks", "transcription", "video", "wf"])],
  ["system", new Set(["ask", "bg", "budget", "codeMetrics", "diag", "diagnose", "error", "feedback", "monitor", "monitorTabs", "perm", "permSettings", "roles", "rules", "settings", "trace", "versions"])],
]);

async function isDirectory(p) {
  try {
    return (await stat(p)).isDirectory();
  } catch {
    return false;
  }
}

function placeholders(text) {
  return [...new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]))].sort().join(",");
}

async function loadCatalogModule(file, preloadedSource = null) {
  const source = preloadedSource ?? (await readFile(file, "utf8"));
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 },
    fileName: file,
  });
  const mod = await import(`data:text/javascript;base64,${Buffer.from(outputText).toString("base64")}`);
  return { mod, lines: source.split("\n") };
}

export async function checkI18nCatalog(rootDir, snapshot = null) {
  const hasI18nDir = snapshot
    ? snapshot.hasDir("src/core/i18n")
    : await isDirectory(path.join(rootDir, "src/core/i18n"));
  if (!hasI18nDir) {
    return { status: "reserved", note: "src/core/i18n does not exist in this tree", findings: [] };
  }
  const dir = path.join(rootDir, CATALOG_DIR);
  const hasCatalogDir = snapshot ? snapshot.hasDir(CATALOG_DIR) : await isDirectory(dir);
  if (!hasCatalogDir) {
    return {
      status: "active",
      severity: "error",
      findings: [{ rule: "i18n-catalog", file: CATALOG_DIR, line: 0, message: "UI text catalog directory is missing" }],
    };
  }
  const findings = [];
  const add = (file, message, line = 0) => findings.push({ rule: "i18n-catalog", file, line, message });
  const indexRel = `${CATALOG_DIR}/index.ts`;
  const indexSource = snapshot
    ? (snapshot.readText(indexRel) ?? "")
    : await readFile(path.join(dir, "index.ts"), "utf8").catch(() => "");
  if (!indexSource) add(indexRel, "catalog index that merges the namespaces is missing");

  const prefix = `${CATALOG_DIR}/`;
  const names = snapshot
    ? snapshot
        .filesUnder(prefix, new Set([".ts"]))
        .map((p) => p.slice(prefix.length))
        .filter((n) => !n.includes("/") && !NON_CATALOG_FILES.has(n))
        .sort()
    : (await readdir(dir)).filter((n) => n.endsWith(".ts") && !NON_CATALOG_FILES.has(n)).sort();

  const loaded = await Promise.all(
    names.map(async (name) => {
      const relPath = `${CATALOG_DIR}/${name}`;
      const preloaded = snapshot ? (snapshot.readText(relPath) ?? null) : null;
      try {
        const res = await loadCatalogModule(path.join(dir, name), preloaded);
        return { name, relPath, ...res, error: null };
      } catch (err) {
        return { name, relPath, mod: null, lines: null, error: err };
      }
    }),
  );

  const namespaceOwners = new Map();
  const seenKeys = new Map();

  for (const { name, relPath, mod, lines, error } of loaded) {
    const base = name.slice(0, -3);
    const exportName = `${base}Catalog`;
    if (indexSource && !new RegExp(`\\.\\.\\.${exportName}\\b`).test(indexSource)) {
      add(relPath, `catalog/index.ts does not merge ${exportName}, so its keys never reach the translator`);
    }
    if (error) {
      add(relPath, `catalog file could not be loaded (catalog files hold data only): ${error.message}`);
      continue;
    }
    const catalog = mod[exportName];
    if (!catalog || typeof catalog !== "object") {
      add(relPath, `must export \`${exportName}\``);
      continue;
    }
    const allowedNamespaces = DOMAIN_NAMESPACES.get(base) ?? new Set([base]);

    for (const ns of allowedNamespaces) {
      const prevOwner = namespaceOwners.get(ns);
      if (prevOwner && prevOwner !== name) {
        add(relPath, `namespace "${ns}" is already owned by ${prevOwner}`);
      } else {
        namespaceOwners.set(ns, name);
      }
    }

    for (const [key, entry] of Object.entries(catalog)) {
      const keyLine = lines.findIndex((l) => l.includes(JSON.stringify(key))) + 1;
      const report = (message) => add(relPath, message, keyLine);
      const dot = key.indexOf(".");
      const keyNs = dot === -1 ? "" : key.slice(0, dot);
      if (!keyNs || !allowedNamespaces.has(keyNs)) {
        report(`key "${key}" belongs in the file of its namespace, not ${name}`);
      }
      const prevKeyFile = seenKeys.get(key);
      if (prevKeyFile) {
        report(`duplicate key "${key}" (already defined in ${prevKeyFile})`);
      } else {
        seenKeys.set(key, name);
      }
      if (!entry || typeof entry !== "object") {
        report(`"${key}" must map to { en, zhCN, zhTW }`);
        continue;
      }
      for (const field of Object.keys(entry)) {
        if (!LOCALES.includes(field)) report(`"${key}" has unknown language "${field}"`);
      }
      for (const locale of LOCALES) {
        const value = entry[locale];
        if (typeof value !== "string" || !value.trim()) report(`"${key}" has no ${locale} text`);
      }
      if (LOCALES.every((l) => typeof entry[l] === "string")) {
        const expected = placeholders(entry.en);
        for (const locale of ["zhCN", "zhTW"]) {
          const got = placeholders(entry[locale]);
          if (got !== expected) report(`"${key}" ${locale} placeholders {${got}} differ from en {${expected}}`);
        }
      }
    }
  }
  return { status: "active", severity: "error", findings };
}
