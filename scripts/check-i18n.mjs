/**
 * Static check #16 (HOTSPOT-I18N-01): the UI text catalog is complete in all three languages.
 *
 * UI text lives in src/core/i18n/catalog/<namespace>.ts, one file per key namespace
 * (the text before the first dot of the key). Each file exports `<namespace>Catalog`,
 * whose entries hold `en`, `zhCN` and `zhTW` side by side. This check loads every
 * catalog file and rejects:
 *   - an entry missing a language, with an empty value, or with an unknown field;
 *   - a key whose namespace does not match its file;
 *   - a `{placeholder}` used in one language but not in another;
 *   - a catalog file that catalog/index.ts does not merge into the lookup.
 */

import { readdir, readFile, stat } from "node:fs/promises";
import path from "node:path";
import ts from "typescript";

const CATALOG_DIR = "src/core/i18n/catalog";
const LOCALES = ["en", "zhCN", "zhTW"];
const NON_CATALOG_FILES = new Set(["index.ts", "types.ts"]);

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
    return { status: "active", severity: "error", findings: [{ rule: "i18n-catalog", file: CATALOG_DIR, line: 0, message: "UI text catalog directory is missing" }] };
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

  for (const { name, relPath, mod, lines, error } of loaded) {
    const ns = name.slice(0, -3);
    const exportName = `${ns}Catalog`;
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
    for (const [key, entry] of Object.entries(catalog)) {
      const keyLine = lines.findIndex((l) => l.includes(JSON.stringify(key))) + 1;
      const report = (message) => add(relPath, message, keyLine);
      if (!key.startsWith(`${ns}.`)) report(`key "${key}" belongs in the file of its namespace, not ${name}`);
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
