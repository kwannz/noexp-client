// E · Static facts: verbatim `pnpm check` / `pnpm metrics`, product vs test lines per crate,
// ten largest source files. Recorded only, never scored.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const SKIP = new Set(["node_modules", "target", "dist", ".git", "gen", "bench", ".worktrees", ".claude", ".test-cache"]);

function walk(dir, exts, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    if (e.isSymbolicLink()) continue;
    const p = path.join(dir, e.name);
    if (e.isDirectory()) {
      if (!SKIP.has(e.name)) walk(p, exts, out);
    } else if (e.isFile() && exts.has(path.extname(e.name))) {
      out.push(p);
    }
  }
  return out;
}

const lineCount = (text) => (text.length === 0 ? 0 : text.split("\n").length - (text.endsWith("\n") ? 1 : 0));

/**
 * Physical lines (blank and comment lines included). A Rust line counts as test code when it
 * is in a file under a `tests/` directory, in a file named `tests*.rs` / `*_test(s).rs`, or
 * inside an inline `#[cfg(test)] mod … { … }` block (brace-matched).
 */
export function splitRustFile(rel, text) {
  const total = lineCount(text);
  const base = path.basename(rel);
  if (rel.split(path.sep).includes("tests") || /^tests.*\.rs$/.test(base) || /_tests?\.rs$/.test(base)) {
    return { prod: 0, test: total };
  }
  const lines = text.split("\n");
  let test = 0;
  for (let i = 0; i < lines.length; i += 1) {
    if (!/^\s*#\[cfg\(test\)\]/.test(lines[i])) continue;
    let j = i + 1;
    while (j < lines.length && (/^\s*#\[/.test(lines[j]) || lines[j].trim() === "")) j += 1;
    if (j >= lines.length || !/^\s*(pub(\([a-z]+\))?\s+)?mod\s+\w+/.test(lines[j])) continue;
    if (/;\s*$/.test(lines[j]) && !lines[j].includes("{")) {
      test += j - i + 1;
      i = j;
      continue;
    }
    let depth = 0;
    let opened = false;
    let k = j;
    for (; k < lines.length; k += 1) {
      for (const ch of lines[k]) {
        if (ch === "{") {
          depth += 1;
          opened = true;
        } else if (ch === "}") depth -= 1;
      }
      if (opened && depth <= 0) break;
    }
    test += Math.min(k, lines.length - 1) - i + 1;
    i = k;
  }
  return { prod: total - test, test };
}

/**
 * Runs the package.json script `name` without a shell, asynchronously so it never blocks
 * concurrent benchmark groups sharing this event loop. stdout and stderr share one file
 * descriptor so the transcript keeps its real order.
 */
async function run(repo, name) {
  const t0 = Date.now();
  const script = JSON.parse(fs.readFileSync(path.join(repo, "package.json"), "utf8")).scripts?.[name] ?? "";
  const command = `pnpm ${name}`;
  const [bin, ...args] = script.split(" ");
  if (bin !== "node" || args.length === 0) {
    return { command, exitCode: null, seconds: 0, output: "", spawnError: `"${script}" is not a node script this benchmark can run without a shell` };
  }
  const logDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-static-"));
  try {
    const logPath = path.join(logDir, "output.log");
    const fd = fs.openSync(logPath, "w");
    let res;
    try {
      res = await new Promise((resolve) => {
        const child = spawn(process.execPath, args, { cwd: repo, stdio: ["ignore", fd, fd] });
        child.once("error", (error) => resolve({ status: null, error }));
        child.once("close", (status) => resolve({ status, error: null }));
      });
    } finally {
      fs.closeSync(fd);
    }
    return { command: `${command} (${script})`, exitCode: res.status, seconds: (Date.now() - t0) / 1000, output: fs.readFileSync(logPath, "utf8"), spawnError: res.error ? String(res.error.message) : null };
  } finally {
    fs.rmSync(logDir, { recursive: true, force: true });
  }
}

export async function runStatic(ctx) {
  const { card, raw, repo } = ctx;
  const out = (raw.E = {});
  const [checkRes, metricsRes] = await Promise.all([run(repo, "check"), run(repo, "metrics")]);
  out.check = checkRes;
  out.metrics = metricsRes;
  const summaryLine = (out.check.output.split("\n").find((l) => l.startsWith("Summary:")) ?? "").trim();
  card.info("E1", "`pnpm check` (verbatim output in the appendix and JSON)", `exit ${out.check.exitCode}; ${summaryLine || "no summary line"}`, "The file-size gate also walks bench/, so this run includes the benchmark's own files.");
  const pick = (label) => (out.metrics.output.split("\n").find((l) => l.includes(label)) ?? "").replace(/\s*\|\s*/g, " ").trim();
  card.info("E2", "`pnpm metrics` (verbatim output in the appendix and JSON)", `exit ${out.metrics.exitCode}; ${pick("Total LOC")}; ${pick("Production Rust LOC")}; ${pick("Production TS/TSX LOC")}; ${pick("Test LOC")}`, "Numbers are the project's own script's; the table below is counted independently.");

  const cratesDir = path.join(repo, "crates");
  const crates = fs.readdirSync(cratesDir, { withFileTypes: true }).filter((e) => e.isDirectory() && !e.name.startsWith(".")).map((e) => e.name).sort();
  const perCrate = [];
  for (const name of crates) {
    const files = walk(path.join(cratesDir, name), new Set([".rs"]));
    let prod = 0;
    let test = 0;
    for (const f of files) {
      const s = splitRustFile(path.relative(repo, f), fs.readFileSync(f, "utf8"));
      prod += s.prod;
      test += s.test;
    }
    perCrate.push({ crate: name, files: files.length, prod, test, testPerProd: prod ? Math.round((test / prod) * 100) / 100 : null });
  }
  const tsFiles = walk(path.join(repo, "src"), new Set([".ts", ".tsx"]));
  const tsLines = tsFiles.reduce((a, f) => a + lineCount(fs.readFileSync(f, "utf8")), 0);
  const nodeTests = walk(path.join(repo, "tests"), new Set([".ts", ".tsx", ".js", ".mjs"]));
  const nodeTestLines = nodeTests.reduce((a, f) => a + lineCount(fs.readFileSync(f, "utf8")), 0);
  out.loc = { perCrate, frontend: { files: tsFiles.length, lines: tsLines }, nodeTests: { files: nodeTests.length, lines: nodeTestLines } };
  const totProd = perCrate.reduce((a, c) => a + c.prod, 0);
  const totTest = perCrate.reduce((a, c) => a + c.test, 0);
  card.info("E3", "Rust product vs test lines per crate (physical lines)", `${totProd} product / ${totTest} test across ${crates.length} crates; frontend src/ ${tsLines} lines in ${tsFiles.length} files; tests/ ${nodeTestLines} lines in ${nodeTests.length} files`, perCrate.map((c) => `${c.crate} ${c.prod}/${c.test}`).join(", "));

  const all = [
    ...walk(path.join(repo, "crates"), new Set([".rs"])),
    ...walk(path.join(repo, "src"), new Set([".ts", ".tsx", ".css"])),
    ...walk(path.join(repo, "tests"), new Set([".ts", ".tsx", ".js", ".mjs"])),
    ...walk(path.join(repo, "scripts"), new Set([".js", ".mjs", ".ts"])),
  ];
  const largest = all
    .map((f) => ({ file: path.relative(repo, f), lines: lineCount(fs.readFileSync(f, "utf8")), bytes: fs.statSync(f).size }))
    .sort((a, b) => b.lines - a.lines)
    .slice(0, 10);
  out.largest = largest;
  card.info("E4", "Ten largest source files", `largest: ${largest[0].file} (${largest[0].lines} lines)`, largest.map((f) => `${f.file} ${f.lines}`).join(", "));

  const table = ["| Crate | Files | Product lines | Test lines | Test/Product |", "|---|---:|---:|---:|---:|", ...perCrate.map((c) => `| ${c.crate} | ${c.files} | ${c.prod} | ${c.test} | ${c.testPerProd ?? "n/a"} |`), `| **total** | ${perCrate.reduce((a, c) => a + c.files, 0)} | ${totProd} | ${totTest} | ${Math.round((totTest / totProd) * 100) / 100} |`].join("\n");
  const big = ["| # | File | Lines | Bytes |", "|---:|---|---:|---:|", ...largest.map((f, i) => `| ${i + 1} | ${f.file} | ${f.lines} | ${f.bytes} |`)].join("\n");
  ctx.appendix.push({ title: "E3 · Product vs test lines per crate (counted by bench, physical lines)", body: table });
  ctx.appendix.push({ title: "E4 · Ten largest source files", body: big });
  ctx.appendix.push({ title: `E1 · \`pnpm check\` verbatim (exit ${out.check.exitCode})`, body: `\`\`\`text\n${out.check.output.trimEnd()}\n\`\`\`` });
  ctx.appendix.push({ title: `E2 · \`pnpm metrics\` verbatim (exit ${out.metrics.exitCode})`, body: `\`\`\`text\n${out.metrics.output.trimEnd()}\n\`\`\`` });
}
