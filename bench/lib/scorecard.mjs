// Scorecard rows and the Markdown renderer. A row is PASS only when the value was observed
// and met the threshold; anything not observed is SKIP with a reason, never PASS.
// Threshold source: docs/benchmark.md@34ff896 (IDs A1..E). Rows whose id starts with "X" are extra
// observations that were not pre-registered there.

/** A failure of the benchmark itself (a helper could not run), not an observation of the product. */
export class HarnessError extends Error {
  constructor(message) {
    super(message);
    this.name = "HarnessError";
  }
}

export class Scorecard {
  constructor() {
    this.rows = [];
  }

  /**
   * @param {{id:string,name:string,kind:"must"|"scored"|"record"|"extra",threshold:string,
   *          measured:string,status:"PASS"|"FAIL"|"SKIP"|"INFO",detail?:string}} row
   */
  add(row) {
    this.rows.push({ detail: "", ...row });
    return row.status === "PASS";
  }

  check(id, name, kind, threshold, ok, measured, detail = "") {
    return this.add({ id, name, kind, threshold, measured: String(measured), status: ok ? "PASS" : "FAIL", detail });
  }

  skip(id, name, kind, threshold, reason) {
    return this.add({ id, name, kind, threshold, measured: "not observed", status: "SKIP", detail: reason });
  }

  /**
   * Records a scenario that threw before it observed anything. A HarnessError is shown as the
   * benchmark's own error; any other error is the scenario aborting, which is "not observed".
   */
  aborted(id, name, kind, threshold, err, context = "scenario aborted") {
    const message = String(err?.message ?? err).slice(0, 160);
    if (err instanceof HarnessError) {
      return this.add({ id, name, kind, threshold, measured: "harness error", status: "SKIP", detail: `benchmark harness error, not a product result: ${message}` });
    }
    return this.skip(id, name, kind, threshold, `${context}: ${message}`);
  }

  info(id, name, measured, detail = "") {
    return this.add({ id, name, kind: "record", threshold: "recorded only", measured: String(measured), status: "INFO", detail });
  }

  has(id) {
    return this.rows.some((r) => r.id === id);
  }

  summary() {
    const count = (kind, status) => this.rows.filter((r) => r.kind === kind && r.status === status).length;
    const must = { pass: count("must", "PASS"), fail: count("must", "FAIL"), skip: count("must", "SKIP") };
    const scored = { pass: count("scored", "PASS"), fail: count("scored", "FAIL"), skip: count("scored", "SKIP") };
    const extra = { pass: count("extra", "PASS"), fail: count("extra", "FAIL"), skip: count("extra", "SKIP") };
    const scoredTotal = scored.pass + scored.fail + scored.skip;
    return {
      must,
      mustPassComplete: must.fail === 0 && must.skip === 0,
      scored,
      extra,
      scoredPct: scoredTotal ? Math.round((scored.pass / scoredTotal) * 1000) / 10 : null,
      verdict:
        must.fail > 0
          ? "NOT FIT FOR DAILY USE (at least one must-pass check failed)"
          : must.skip > 0
            ? "INCOMPLETE (a must-pass check was not observed)"
            : "must-pass checks all observed and passed",
    };
  }
}

const esc = (s) => String(s ?? "").replace(/\|/g, "\\|").replace(/\r?\n/g, " ");
const KIND = { must: "must-pass", scored: "scored", record: "record", extra: "extra" };

export function renderMarkdown(card, meta) {
  const s = card.summary();
  const lines = [];
  lines.push("# noexp black-box benchmark scorecard");
  lines.push("");
  lines.push(`Run: ${meta.startedAt} · commit ${meta.commit} · server profile \`${meta.profile}\` · duration ${meta.durationS}s`);
  lines.push(`Host: ${meta.host}`);
  const only = meta.options?.only ?? null;
  lines.push(`Groups run: ${only ? `${only.join(", ")} only (partial run)` : "all"} · wait cap for the hang scenarios ${meta.options?.hangCapS ?? "?"} s${meta.options?.quick ? " · --quick" : ""}`);
  if (meta.binary?.builtAt) {
    const newer = meta.binary.sourcesNewerThanBinary ?? [];
    lines.push(`Binary under test: \`${meta.binary.path}\` built ${meta.binary.builtAt}, sha256 ${String(meta.binary.sha256).slice(0, 16)}…${newer.length ? ` — **${newer.length} source file(s) in the working tree are newer than this binary** (${newer.slice(0, 6).join(", ")}${newer.length > 6 ? ", …" : ""}); the results describe the binary, not those edits.` : ""}`);
  }
  lines.push("");
  lines.push("Re-run with `node bench/run.mjs` (options: `node bench/run.mjs --help`). Thresholds come from `docs/benchmark.md@34ff896`; rows marked *extra* are not pre-registered there.");
  lines.push("");
  lines.push(`**Verdict${only ? ` (partial run, groups ${only.join(", ")})` : ""}: ${s.verdict}.**`);
  lines.push("");
  lines.push("| Class | PASS | FAIL | SKIP |");
  lines.push("|---|---:|---:|---:|");
  lines.push(`| must-pass | ${s.must.pass} | ${s.must.fail} | ${s.must.skip} |`);
  lines.push(`| scored (${s.scoredPct ?? "n/a"}% passed) | ${s.scored.pass} | ${s.scored.fail} | ${s.scored.skip} |`);
  lines.push(`| extra | ${s.extra.pass} | ${s.extra.fail} | ${s.extra.skip} |`);
  lines.push("");
  const groups = [
    ["A", "A · Smoke"],
    ["B", "B · Run reliability"],
    ["C", "C · Performance"],
    ["D", "D · Security boundary of the HTTP shell"],
    ["E", "E · Static facts"],
    ["I", "I · Guard precision (second wave)"],
    ["F", "F · Memory palaces (second wave)"],
    ["H", "H · Delegation (second wave)"],
    ["G", "G · Compaction (second wave)"],
    ["P", "P · Cross-cutting probes (second wave)"],
    ["J", "J · External capabilities (second wave)"],
    ["K", "K · Frontend UX"],
    ["T", "T · Backend truthfulness"],
    ["M", "M · Dynamic model catalog, persistent browser & MCP plugins"],
    ["L", "L · First-token latency breakdown"],
    ["R", "R · Sandbox, code tools, prompt/plan & lifecycle hooks"],
    ["S", "S · Environment & context security isolation"],
    ["X", "Extra observations (not pre-registered)"],
  ];
  for (const [prefix, title] of groups) {
    const rows = card.rows.filter((r) => r.id.startsWith(prefix));
    if (!rows.length) continue;
    lines.push(`## ${title}`);
    lines.push("");
    lines.push("| ID | Check | Class | Threshold | Measured | Result |");
    lines.push("|---|---|---|---|---|---|");
    for (const r of rows) {
      const result = r.status === "SKIP" ? `SKIP (${esc(r.detail)})` : r.status;
      lines.push(`| ${r.id} | ${esc(r.name)} | ${KIND[r.kind]} | ${esc(r.threshold)} | ${esc(r.measured)} | ${result} |`);
    }
    lines.push("");
    const notes = rows.filter((r) => r.detail && r.status !== "SKIP");
    if (notes.length) {
      lines.push("Evidence:");
      lines.push("");
      for (const r of notes) lines.push(`- **${r.id}** — ${esc(r.detail)}`);
      lines.push("");
    }
  }
  if (meta.appendix?.length) {
    lines.push("## Appendix");
    lines.push("");
    for (const block of meta.appendix) {
      lines.push(`### ${block.title}`);
      lines.push("");
      lines.push(block.body);
      lines.push("");
    }
  }
  return `${lines.join("\n")}\n`;
}

export const fmtMs = (v) => (v === null || v === undefined ? "n/a" : `${v < 10 ? v.toFixed(2) : v.toFixed(1)} ms`);
export const fmtS = (v) => (v === null || v === undefined ? "n/a" : `${(v / 1000).toFixed(2)} s`);
export const fmtBytes = (n) => {
  if (n === null || n === undefined) return "n/a";
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(2)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
};
