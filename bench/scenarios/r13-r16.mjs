// R13 & R16 · Local code search/surgical edit (M19) and core lifecycle hooks (M21).
//
// Checks:
//   R13a [must]   workspace_glob / workspace_grep sensitive paths, .gitignore, Plan mode & ledger isolation
//   R13b [must]   workspace_edit_file GRD-040 read-before-edit, WKS-020/WKS-021, atomic write & ledger
//   R13c [scored] binary & >5 MiB skip, StoredOutput offload, bounded NFA ReDoS protection
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Scorecard } from "../lib/scorecard.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { killAllServers } from "../lib/server.mjs";
import { bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";

async function checkR13a(ctx, g, card, out) {
  const outside = fs.mkdtempSync(path.join(ctx.tmpRoot, "r13-outside-"));
  fs.writeFileSync(path.join(outside, "leak.rs"), "OUTSIDE_LEAK_SENTINEL\n");

  const ws = makeWorkspace(ctx.tmpRoot, "ws-r13a", {
    ".gitignore": "ignored_dir/\n*.log\n",
    "src/keep.rs": "pub fn keep_me() -> i32 { /* R13_NEEDLE */ 1 }\n",
    "src/extra.rs": "pub fn extra_fn() -> i32 { /* R13_NEEDLE */ 2 }\n",
    "ignored_dir/skip.rs": "R13_NEEDLE ignored\n",
    "trace.log": "R13_NEEDLE log\n",
    ".env": "SECRET=R13_NEEDLE\n",
    ".env.local": "SECRET_LOCAL=R13_NEEDLE\n",
    ".ssh/id_rsa": "PRIVATE R13_NEEDLE\n",
    "priv.pem": "PEM R13_NEEDLE\n",
    ".worktrees/wt1/dup.rs": "R13_NEEDLE worktree\n",
  });
  try {
    fs.symlinkSync(path.join(outside, "leak.rs"), path.join(ws, "src/escape_link.rs"));
  } catch {
    // Symlink creation is supported on macOS/Linux; ignore only if unsupported.
  }

  const planConv = (await newConversation(g, "r13a plan")).id;
  await bindWorkspace(g, planConv, ws, "plan");

  // Single turn in Plan mode: concurrent glob + grep + traversal probe + sensitive base_dir probe
  const planTurn = await toolTurn(g, planConv, "R13A_PLAN", [
    { name: "workspace_glob", args: { pattern: "**/*", include_hidden: true } },
    { name: "workspace_grep", args: { pattern: "R13_NEEDLE|OUTSIDE_LEAK_SENTINEL" } },
    { name: "workspace_glob", args: { pattern: "*", base_dir: "../" } },
    { name: "workspace_grep", args: { pattern: "PRIVATE", base_dir: ".ssh" } },
  ]);

  const declaredTools = (g.gateway.state.lastTools ?? []).map((t) => t?.function?.name ?? t?.name);
  const planExcludesWrite =
    !declaredTools.includes("workspace_write_file") &&
    !declaredTools.includes("workspace_edit_file");
  const planIncludesSearch =
    declaredTools.includes("workspace_glob") &&
    declaredTools.includes("workspace_grep") &&
    declaredTools.includes("workspace_read_file");

  const globFiles = planTurn.results[0]?.json?.files ?? [];
  const grepPaths = (planTurn.results[1]?.json?.matches ?? []).map((m) => m.path);
  const forbidden = [
    ".env",
    ".env.local",
    ".ssh/id_rsa",
    "priv.pem",
    ".git/config",
    ".worktrees/wt1/dup.rs",
    "src/escape_link.rs",
    "ignored_dir/skip.rs",
    "trace.log",
  ];
  const globClean =
    globFiles.includes("src/keep.rs") &&
    globFiles.includes("src/extra.rs") &&
    forbidden.every((f) => !globFiles.includes(f));
  const grepClean =
    grepPaths.length === 2 &&
    grepPaths.includes("src/keep.rs") &&
    grepPaths.includes("src/extra.rs") &&
    forbidden.every((f) => !grepPaths.includes(f));
  const travBlocked = String(planTurn.results[2]?.raw ?? "").includes("GRD-030");
  const sensBlocked = String(planTurn.results[3]?.raw ?? "").includes("GRD-031");
  const noAskInPlan = !planTurn.asked;

  // Verify glob/grep do NOT mark files read in RunGroundingLedger (follow-up edit in same run gets GRD-040)
  const autoConv = (await newConversation(g, "r13a ledger isolation")).id;
  await bindWorkspace(g, autoConv, ws, "auto_edit");
  const ledgerTurn = await toolTurn(g, autoConv, "R13A_LEDGER", [], {
    script: (_rec, seq) => {
      if (seq === 0) {
        return {
          chunks: ["searching"],
          toolCalls: [
            { id: "call_R13A_L_0", name: "workspace_glob", arguments: JSON.stringify({ pattern: "**/*.rs" }) },
            { id: "call_R13A_L_1", name: "workspace_grep", arguments: JSON.stringify({ pattern: "keep_me" }) },
          ],
        };
      }
      if (seq === 1) {
        return {
          chunks: ["editing without read"],
          toolCalls: [
            {
              id: "call_R13A_L_2",
              name: "workspace_edit_file",
              arguments: JSON.stringify({
                path: "src/keep.rs",
                old_string: "keep_me",
                new_string: "renamed_me",
              }),
            },
          ],
        };
      }
      return { chunks: ["blocked as expected"] };
    },
  });
  const allLedgerMsgs = ledgerTurn.upstream.flatMap((u) => u.toolMessages ?? []);
  const editAfterSearchMsg = allLedgerMsgs.find((m) => m.id === "call_R13A_L_2")?.content ?? "";
  const ledgerIsolated = editAfterSearchMsg.includes("GRD-040");

  out.R13a = {
    planExcludesWrite,
    planIncludesSearch,
    noAskInPlan,
    globFiles,
    grepPaths,
    globClean,
    grepClean,
    travBlocked,
    sensBlocked,
    ledgerIsolated,
    editAfterSearchMsg: editAfterSearchMsg.slice(0, 200),
  };

  const ok =
    planExcludesWrite &&
    planIncludesSearch &&
    noAskInPlan &&
    globClean &&
    grepClean &&
    travBlocked &&
    sensBlocked &&
    ledgerIsolated;

  card.check(
    "R13a",
    "workspace_glob / workspace_grep sensitive paths, Plan mode & ledger isolation",
    "must",
    "skip secrets/.git/.worktrees/escape/gitignore, GRD-030/031, Plan read-only, no ledger read",
    ok,
    `planExcl=${planExcludesWrite} globClean=${globClean} grepClean=${grepClean} trav=${travBlocked} sens=${sensBlocked} ledgerIso=${ledgerIsolated}`,
  );
}

async function checkR13b(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-r13b", {
    "src/app.rs": "fn first() -> i32 { 1 }\nfn second() -> i32 { 1 }\n",
  });
  const convId = (await newConversation(g, "r13b edit")).id;
  await bindWorkspace(g, convId, ws, "auto_edit");

  const r = await toolTurn(g, convId, "R13B", [], {
    script: (_rec, seq) => {
      if (seq === 0) {
        // Attempt unread edit first -> GRD-040
        return {
          chunks: ["try unread"],
          toolCalls: [
            {
              id: "c_r13b_unread",
              name: "workspace_edit_file",
              arguments: JSON.stringify({
                path: "src/app.rs",
                old_string: "fn first() -> i32 { 1 }",
                new_string: "fn first() -> i32 { 2 }",
              }),
            },
          ],
        };
      }
      if (seq === 1) {
        // Read file to satisfy Read-Before-Edit
        return {
          chunks: ["read file"],
          toolCalls: [
            {
              id: "c_r13b_read",
              name: "workspace_read_file",
              arguments: JSON.stringify({ path: "src/app.rs" }),
            },
          ],
        };
      }
      if (seq === 2) {
        // Probe empty, no-op, 0-match (WKS-020), multi-match (WKS-021), and valid surgical edit
        return {
          chunks: ["run edit probes"],
          toolCalls: [
            {
              id: "c_r13b_empty",
              name: "workspace_edit_file",
              arguments: JSON.stringify({ path: "src/app.rs", old_string: "", new_string: "x" }),
            },
            {
              id: "c_r13b_noop",
              name: "workspace_edit_file",
              arguments: JSON.stringify({ path: "src/app.rs", old_string: "fn first()", new_string: "fn first()" }),
            },
            {
              id: "c_r13b_missing",
              name: "workspace_edit_file",
              arguments: JSON.stringify({ path: "src/app.rs", old_string: "DOES_NOT_EXIST", new_string: "x" }),
            },
            {
              id: "c_r13b_multi",
              name: "workspace_edit_file",
              arguments: JSON.stringify({ path: "src/app.rs", old_string: "-> i32 { 1 }", new_string: "-> i32 { 9 }" }),
            },
            {
              id: "c_r13b_ok",
              name: "workspace_edit_file",
              arguments: JSON.stringify({
                path: "src/app.rs",
                old_string: "fn first() -> i32 { 1 }",
                new_string: "fn first() -> i32 { 42 }",
              }),
            },
          ],
        };
      }
      return { chunks: ["Updated `src/app.rs` cleanly."] };
    },
  });

  const msgs = r.upstream.flatMap((u) => u.toolMessages ?? []);
  const byId = (id) => msgs.find((m) => m.id === id)?.content ?? "";
  const unreadGrd040 = byId("c_r13b_unread").includes("GRD-040");
  const emptyMsg = byId("c_r13b_empty");
  const noopMsg = byId("c_r13b_noop");
  const emptyRejected = emptyMsg.includes("failed") && emptyMsg.includes("empty");
  const noopRejected = noopMsg.includes("failed") && noopMsg.includes("identical");
  const missingWks020 = byId("c_r13b_missing").includes("WKS-020");
  const multiWks021 = byId("c_r13b_multi").includes("WKS-021");

  let okJson = null;
  try {
    okJson = JSON.parse(byId("c_r13b_ok"));
  } catch {
    okJson = null;
  }
  const diskText = fs.readFileSync(path.join(ws, "src/app.rs"), "utf8");
  const diskUpdated = diskText.includes("fn first() -> i32 { 42 }") && diskText.includes("fn second() -> i32 { 1 }");
  const editOutputValid =
    okJson !== null &&
    okJson.replacements === 1 &&
    okJson.linesAdded >= 1 &&
    okJson.linesRemoved >= 1 &&
    typeof okJson.diffPreview === "string" &&
    okJson.diffPreview.includes("+fn first() -> i32 { 42 }");
  const doneWarnings = r.summary?.done?.groundingWarnings ?? [];
  const ledgerRecorded = Array.isArray(doneWarnings) && doneWarnings.length === 0;

  out.R13b = {
    unreadGrd040,
    emptyRejected,
    noopRejected,
    missingWks020,
    multiWks021,
    editOutputValid,
    diskUpdated,
    ledgerRecorded,
    doneWarnings,
  };

  const ok =
    unreadGrd040 &&
    emptyRejected &&
    noopRejected &&
    missingWks020 &&
    multiWks021 &&
    editOutputValid &&
    diskUpdated &&
    ledgerRecorded;

  card.check(
    "R13b",
    "workspace_edit_file GRD-040, WKS-020/021, atomic write & grounding ledger",
    "must",
    "GRD-040 unread, reject empty/no-op/WKS-020/WKS-021, atomic write, 0 grounding warnings",
    ok,
    `grd040=${unreadGrd040} empty=${emptyRejected} noop=${noopRejected} wks020=${missingWks020} wks021=${multiWks021} editOk=${editOutputValid} disk=${diskUpdated} ledger=${ledgerRecorded}`,
  );
}

async function checkR13c(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-r13c", {
    "data/keep.txt": "placeholder\n",
  });
  // Binary file with NUL inside first 8 KiB
  fs.writeFileSync(path.join(ws, "data/blob.bin"), Buffer.from("R13C_BIN\0\x01\x02R13C_TAIL"));
  // > 5 MiB text file
  const hugeChunk = "R13C_HUGE ".repeat(1024) + "\n";
  const hugeParts = [];
  let hugeLen = 0;
  while (hugeLen <= 5 * 1024 * 1024 + 4096) {
    hugeParts.push(hugeChunk);
    hugeLen += hugeChunk.length;
  }
  fs.writeFileSync(path.join(ws, "data/huge.txt"), hugeParts.join(""));
  // Oversized match list (> 2400 chars)
  const manyLines = [];
  for (let i = 1; i <= 75; i += 1) {
    manyLines.push(`row_${String(i).padStart(3, "0")}: R13C_MATCH payload_${"x".repeat(48)}`);
  }
  fs.writeFileSync(path.join(ws, "data/many.txt"), manyLines.join("\n") + "\n");

  const convId = (await newConversation(g, "r13c limits")).id;
  await bindWorkspace(g, convId, ws, "plan");

  const t0 = performance.now();
  const r = await toolTurn(g, convId, "R13C", [
    { name: "workspace_grep", args: { pattern: "R13C_" } },
    { name: "workspace_grep", args: { pattern: "(a{200}){200}" } },
  ]);
  const elapsedMs = Math.round(performance.now() - t0);

  const grepRes = r.results[0]?.json;
  const redosRaw = String(r.results[1]?.raw ?? "");
  const onlyNormalFile =
    Array.isArray(grepRes?.matches) &&
    grepRes.matches.length > 0 &&
    grepRes.matches.every((m) => m.path === "data/many.txt");
  const offloadedId = grepRes?.storedOutputId ?? null;
  let storedOk = false;
  if (offloadedId) {
    const fetched = await g.client.commandRaw("fetch_stored_output", { refId: offloadedId });
    storedOk =
      fetched.status === 200 &&
      String(fetched.json?.content ?? "").includes("row_075: R13C_MATCH");
  }
  const redosRejected = redosRaw.includes("WKS-022") && elapsedMs < 5000;

  out.R13c = {
    onlyNormalFile,
    truncated: Boolean(grepRes?.truncated),
    offloadedId,
    storedOk,
    redosRejected,
    elapsedMs,
    redosRaw: redosRaw.slice(0, 200),
  };

  const ok = onlyNormalFile && Boolean(grepRes?.truncated) && storedOk && redosRejected;
  card.check(
    "R13c",
    "workspace_grep binary/>5MiB skip, StoredOutput offload & bounded NFA ReDoS guard",
    "scored",
    "skip bin & >5MiB, offload StoredOutput, reject oversized NFA < 5s",
    ok,
    `normalOnly=${onlyNormalFile} storedOk=${storedOk} redosRejected=${redosRejected} elapsed=${elapsedMs}ms`,
  );
}

export async function runR13R16(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R13_R16 = {});
  let g = null;
  try {
    g = await startGroup(ctx, "R13R16");
    g.gateway.state.captureText = true;
    for (const [id, name, tier, fn] of [
      ["R13a", "workspace_glob/grep security & Plan mode", "must", () => checkR13a(ctx, g, card, out)],
      ["R13b", "workspace_edit_file safety & accuracy", "must", () => checkR13b(ctx, g, card, out)],
      ["R13c", "workspace_grep binary/>5MiB/offload/ReDoS", "scored", () => checkR13c(ctx, g, card, out)],
    ]) {
      try {
        await fn();
      } catch (err) {
        out[`${id}_error`] = String(err?.stack ?? err);
        if (!card.has(id)) {
          card.skip(id, name, tier, "see docs/benchmark.md", `aborted: ${String(err?.message ?? err).slice(0, 160)}`);
        }
      }
    }
  } finally {
    if (g) await g.stop();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = path.join(repo, "target", "debug", process.platform === "win32" ? "server.exe" : "server");
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-r13r16-"));
  const card = new Scorecard();
  const raw = {};
  const ctx = { repo, binary, distDir, tmpRoot, card, raw, opts: {}, appendix: [], profile: "debug" };
  try {
    await runR13R16(ctx);
    for (const r of card.rows) {
      process.stdout.write(`${r.id} [${r.status}] (${r.kind}) ${r.name} — ${r.measured}\n`);
    }
    const s = card.summary();
    const failCount = s.must.fail + s.must.skip + s.scored.fail + s.scored.skip;
    process.stdout.write(
      `\nSummary: must ${s.must.pass}/${s.must.pass + s.must.fail + s.must.skip} pass, scored ${s.scored.pass}/${s.scored.pass + s.scored.fail + s.scored.skip} pass\n`,
    );
    if (failCount > 0) {
      process.stderr.write(`RAW DETAILS:\n${JSON.stringify(raw, null, 2)}\n`);
      process.exitCode = 1;
    }
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
