/**
 * Static check #19 (XC-10): `NOEXP_*` environment variables live in one registry.
 *
 * Every variable the Rust code reads is declared once in `crates/kernel/src/env.rs` with its
 * name, type, default, parse rule and description, and read through that entry, which parses
 * strictly (`CFG-001` instead of a silent default). This rule keeps it that way:
 *
 * 1. Production Rust under `crates/<crate>/src` must not contain the literal `"NOEXP_` outside
 *    the registry: name a variable through its entry (`kernel::env::TEST_MODE.name`). Test code
 *    is exempt: `tests/` directories, `tests.rs` files and `#[cfg(test)]` modules.
 * 2. The README table of variables, between `<!-- env-registry:start -->` and
 *    `<!-- env-registry:end -->`, must equal the table generated from the registry. Regenerate
 *    it with `node scripts/check-env-registry.mjs --write`.
 *
 * A registry entry this script cannot read, or a registry with no entry at all, fails the rule
 * instead of passing with nothing checked. A tree without the registry file (a check fixture)
 * is reported as reserved unless it contains a `"NOEXP_` literal, which still fails.
 */

import { readdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const ENV_REGISTRY = "crates/kernel/src/env.rs";
const README = "README.md";
const START = "<!-- env-registry:start -->";
const END = "<!-- env-registry:end -->";
const RULE = "env-registry";

async function rustFiles(dir, out = []) {
  let entries;
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) await rustFiles(full, out);
    else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(full);
  }
  return out;
}

const relPath = (rootDir, file) => path.relative(rootDir, file).split(path.sep).join("/");

function parseValue(raw) {
  const value = raw.trim();
  if (value.startsWith('"')) return JSON.parse(value);
  if (value === "true" || value === "false") return value === "true";
  if (value === "u64::MAX") return Infinity;
  if (/^[0-9_]+$/.test(value)) return Number(value.replace(/_/g, ""));
  if (value.startsWith("&[")) return [...value.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
  if (value.startsWith("option_env!")) return null;
  throw new Error(`unreadable value ${value}`);
}

/** Reads every `pub const NAME: KindVar = KindVar { field: value, .. };` entry of the registry. */
export function parseEnvRegistry(text) {
  const vars = [];
  const errors = [];
  const declared = [...text.matchAll(/^pub const (\w+): (\w+Var) = /gm)].map((m) => m[1]);
  for (const m of text.matchAll(/^pub const (\w+): (\w+Var) = \2 \{\n([\s\S]*?)\n\};/gm)) {
    const fields = {};
    try {
      // rustfmt moves a long value onto the next line: `doc:\n        "…",`.
      for (const line of m[3].replace(/^( {4}\w+):\n\s+/gm, "$1: ").split("\n")) {
        const field = line.match(/^ {4}(\w+): (.*),$/);
        if (!field) throw new Error(`unreadable line ${line.trim()}`);
        fields[field[1]] = parseValue(field[2]);
      }
      if (typeof fields.name !== "string" || typeof fields.doc !== "string") {
        throw new Error("missing name or doc");
      }
      vars.push({ constName: m[1], kind: m[2], ...fields });
    } catch (err) {
      errors.push(`${m[1]}: ${err.message}`);
    }
  }
  const parsed = new Set(vars.map((v) => v.constName));
  for (const name of declared) {
    if (!parsed.has(name) && !errors.some((e) => e.startsWith(`${name}:`))) {
      errors.push(`${name}: not written as \`pub const ${name}: KindVar = KindVar { .. };\``);
    }
  }
  return { vars, errors };
}

const formatNumber = (n) => (n === Infinity ? "no limit" : n.toLocaleString("en-US"));

function describe(v) {
  switch (v.kind) {
    case "FlagVar":
      return ["`1`/`true` or `0`/`false`", v.default ? "on" : "off"];
    case "CountVar":
      return [
        v.max === Infinity
          ? `whole number, at least ${formatNumber(v.min)}`
          : `whole number, ${formatNumber(v.min)} to ${formatNumber(v.max)}`,
        formatNumber(v.default),
      ];
    case "ChoiceVar":
      return [v.choices.map((c) => `\`${c}\``).join(" or "), v.default];
    case "TextVar":
      return ["text", v.default];
    case "ListVar":
      return ["comma-separated list", "none"];
    case "PathVar":
      return ["path", v.default];
    case "BuildVar":
      return ["text, read when the app is compiled", "none"];
    default:
      throw new Error(`unknown variable type ${v.kind}`);
  }
}

/** The README table, one row per registry entry in declaration order. */
export function renderEnvTable(vars) {
  const rows = vars.map((v) => {
    const [type, def] = describe(v);
    return `| \`${v.name}\` | ${type} | ${def} | ${v.doc} |`;
  });
  return [
    "| Variable | Value | Default | Meaning |",
    "|---|---|---|---|",
    ...rows,
  ].join("\n");
}

function readmeBlock(readme) {
  const start = readme.indexOf(START);
  const end = readme.indexOf(END);
  if (start === -1 || end === -1 || end < start) return null;
  return { start: start + START.length, end };
}

async function registryTable(rootDir, snapshot = null) {
  const text = snapshot
    ? (snapshot.hasFile(ENV_REGISTRY) ? snapshot.readText(ENV_REGISTRY) : null)
    : await readFile(path.join(rootDir, ENV_REGISTRY), "utf8").catch(() => null);
  if (text === null) return { errors: [`${ENV_REGISTRY} is missing`] };
  const { vars, errors } = parseEnvRegistry(text);
  if (vars.length === 0 && errors.length === 0) errors.push("no variable is declared");
  for (const v of vars) {
    try {
      describe(v);
    } catch (err) {
      errors.push(`${v.constName}: ${err.message}`);
    }
  }
  return errors.length > 0 ? { errors } : { errors, table: renderEnvTable(vars) };
}

export async function checkEnvRegistry(rootDir, stripRustTestModules, snapshot = null) {
  const registryExists = snapshot
    ? snapshot.hasFile(ENV_REGISTRY)
    : await readFile(path.join(rootDir, ENV_REGISTRY), "utf8").then(
        () => true,
        () => false,
      );
  const findings = [];
  if (snapshot) {
    if (snapshot.hasDir("crates")) {
      for (const rel of snapshot.filesUnder("crates/", new Set([".rs"]))) {
        const parts = rel.split("/");
        if (parts.length < 4 || parts[2] !== "src") continue;
        if (rel === ENV_REGISTRY || rel.includes("/tests/") || rel.endsWith("/tests.rs")) continue;
        const raw = snapshot.readText(rel) ?? "";
        if (!raw.includes('"NOEXP_')) continue;
        const lines = snapshot.rustStrippedLines(rel, stripRustTestModules);
        lines.forEach((line, index) => {
          if (line.includes('"NOEXP_')) {
            findings.push({
              rule: RULE,
              file: rel,
              line: index + 1,
              message: `"NOEXP_ literal outside ${ENV_REGISTRY}: declare the variable in the registry and read or name it through its entry (kernel::env::…)`,
            });
          }
        });
      }
    }
  } else {
    const crates = await readdir(path.join(rootDir, "crates"), { withFileTypes: true }).catch(() => []);
    for (const crate of crates.filter((entry) => entry.isDirectory())) {
      for (const file of await rustFiles(path.join(rootDir, "crates", crate.name, "src"))) {
        const rel = relPath(rootDir, file);
        if (rel === ENV_REGISTRY || rel.includes("/tests/") || rel.endsWith("/tests.rs")) continue;
        const lines = stripRustTestModules(await readFile(file, "utf8"));
        lines.forEach((line, index) => {
          if (line.includes('"NOEXP_')) {
            findings.push({
              rule: RULE,
              file: rel,
              line: index + 1,
              message: `"NOEXP_ literal outside ${ENV_REGISTRY}: declare the variable in the registry and read or name it through its entry (kernel::env::…)`,
            });
          }
        });
      }
    }
  }

  if (!registryExists) {
    // A tree without the registry (a check fixture) has nothing to compare; a NOEXP_ literal
    // found above still fails, so deleting the registry cannot hide a scattered variable.
    if (findings.length > 0) return { status: "active", severity: "error", findings };
    return { status: "reserved", note: `${ENV_REGISTRY} does not exist in this tree`, findings };
  }
  const { errors, table } = await registryTable(rootDir, snapshot);
  for (const error of errors) {
    findings.push({ rule: RULE, file: ENV_REGISTRY, line: 1, message: `registry entry unreadable: ${error}` });
  }
  if (table !== undefined) {
    const readme = snapshot
      ? (snapshot.readText(README) ?? "")
      : await readFile(path.join(rootDir, README), "utf8").catch(() => "");
    const block = readmeBlock(readme);
    if (block === null) {
      findings.push({ rule: RULE, file: README, line: 1, message: `missing ${START} … ${END} block for the environment variable table` });
    } else if (readme.slice(block.start, block.end).trim() !== table) {
      const line = readme.slice(0, block.start).split("\n").length;
      findings.push({
        rule: RULE,
        file: README,
        line,
        message: `environment variable table differs from ${ENV_REGISTRY}; run node scripts/check-env-registry.mjs --write`,
      });
    }
  }
  return { status: "active", severity: "error", findings };
}

/** Rewrites the README table from the registry. */
export async function writeEnvTable(rootDir) {
  const { errors, table } = await registryTable(rootDir);
  if (table === undefined) throw new Error(errors.join("; "));
  const readmePath = path.join(rootDir, README);
  const readme = await readFile(readmePath, "utf8");
  const block = readmeBlock(readme);
  if (block === null) throw new Error(`${README} has no ${START} … ${END} block`);
  await writeFile(readmePath, `${readme.slice(0, block.start)}\n${table}\n${readme.slice(block.end)}`);
}

const isCliEntry =
  process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isCliEntry) {
  if (!process.argv.includes("--write")) {
    console.error("usage: node scripts/check-env-registry.mjs --write");
    process.exitCode = 2;
  } else {
    writeEnvTable(path.resolve(".")).catch((err) => {
      console.error(`env registry: ${err.message}`);
      process.exitCode = 1;
    });
  }
}
