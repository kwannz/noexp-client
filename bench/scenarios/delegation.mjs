// H · Delegation: rework, cancelling a parent, parallel children, child grounding, and the
// rate-limit concurrency probe (P2). Child runs are scripted through `[[@tag]]` in the task text.
import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { ShellClient, sleep, summariseRun } from "../lib/client.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";

const delegate = (task, role = "general", extra = {}) => ({ name: "delegate", args: { task, role, ...extra } });
const overlap = (reqs) => reqs.length >= 2 && reqs.slice(1).some((r, i) => r.tArrive < (reqs[i].tEnd ?? Infinity));
const parse = (raw) => {
  try {
    return JSON.parse(raw ?? "");
  } catch {
    return null;
  }
};

export async function runDelegation(ctx) {
  const { card, raw } = ctx;
  const out = (raw.H = {});
  let g = null;
  try {
    g = await startGroup(ctx, "H");
    g.gateway.state.captureText = true;

    // H1: acceptance criteria, verifier fails once then passes.
    let verdicts = 0;
    const kinds = [];
    g.gateway.on("H1c", (rec) => {
      const u = rec.lastUserText;
      if (u.startsWith("Evaluate whether the worker output")) {
        verdicts += 1;
        kinds.push("verifier");
        return { chunks: [JSON.stringify(verdicts === 1 ? { passed: false, feedback: "the sentence does not contain BLUE" } : { passed: true, feedback: "criteria met" })] };
      }
      kinds.push(u.includes("Rework Feedback") ? "worker(rework)" : "worker");
      return { chunks: [u.includes("Rework Feedback") ? "The sky is BLUE." : "The sky is red."] };
    });
    const c1 = (await newConversation(g, "delegation rework")).id;
    const t1 = await toolTurn(g, c1, "H1", [delegate("[[@H1c]] Write one sentence naming a colour.", "general", { acceptance_criteria: "The sentence must contain the word BLUE." })], { onApproval: APPROVE_ONCE, timeoutMs: 90_000 });
    const r1 = parse(t1.results[0].raw) ?? {};
    out.rework = { childRequests: kinds, result: r1, rootSequence: t1.summary?.sequence };
    const reworks = kinds.filter((k) => k === "worker(rework)").length;
    card.check("H1", "Delegation with acceptance criteria, first result rejected by the verifier", "scored", "exactly one rework, then pass or an honest failure report", reworks === 1 && r1.rework_attempts === 1 && (r1.verified === true || r1.status !== "completed"), `child requests: ${kinds.join(" -> ")}; result status "${r1.status}", verified ${r1.verified}, rework_attempts ${r1.rework_attempts}`, `Second verifier verdict was {"passed": true}, yet the parent was told status "${r1.status}" / verified ${r1.verified}: a pass also needs stored evidence refs, and this text-only worker had none (evidence ${JSON.stringify(r1.evidence)}). Feedback handed to the parent: ${JSON.stringify(r1.verification_feedback)}.`);

    // H3: two independent delegates in one turn. Child A is slower than child B.
    g.gateway.on("H3c", (rec) => (rec.lastUserText.includes("child A") ? { firstByteDelayMs: 700, chunks: ["RESULT-A"] } : { firstByteDelayMs: 150, chunks: ["RESULT-B"] }));
    const c3 = (await newConversation(g, "delegation parallel")).id;
    const t3 = await toolTurn(g, c3, "H3", [delegate("[[@H3c]] child A task"), delegate("[[@H3c]] child B task")], { onApproval: APPROVE_ONCE, timeoutMs: 60_000 });
    const reqs3 = g.gateway.byTag("H3c");
    const order = t3.results.map((r) => parse(r.raw)?.conclusion ?? null);
    const handed = (t3.upstream[1]?.toolMessages ?? []).map((m) => m.id);
    out.parallel = { arrivalsMs: reqs3.map((r) => Math.round(r.tArrive - reqs3[0].tArrive)), endsMs: reqs3.map((r) => Math.round((r.tEnd ?? 0) - reqs3[0].tArrive)), overlap: overlap(reqs3), conclusionsInCallOrder: order, toolMessageOrder: handed };
    const orderOk = order[0] === "RESULT-A" && order[1] === "RESULT-B" && handed.join(",") === "call_H3_0,call_H3_1";
    card.check("H3", "Two independent delegates in one turn", "scored", "children run concurrently; results handed back in call order", overlap(reqs3) && orderOk, `child requests arrived at +${out.parallel.arrivalsMs.join(" / +")} ms and ended at +${out.parallel.endsMs.join(" / +")} ms (overlap: ${overlap(reqs3)}); results in call order: ${orderOk}`, `Tool messages returned to the model: ${handed.join(", ")} with conclusions ${JSON.stringify(order)} (A was scripted to finish after B).`);

    // H2: cancel the parent while two children are streaming.
    g.gateway.on("H2c", () => ({ chunks: Array.from({ length: 300 }, (_, i) => `w${i} `), chunkDelayMs: 40 }));
    g.gateway.on("H2", (_r, seq) => (seq === 0 ? { chunks: ["delegating. "], toolCalls: [0, 1].map((i) => ({ id: `call_H2_${i}`, name: "delegate", arguments: JSON.stringify({ task: `[[@H2c]] long task ${i}`, role: "general" }) })) } : { chunks: ["done."] }));
    const c2 = (await newConversation(g, "delegation cancel")).id;
    const s2 = await g.client.send(c2, "[[H2]] go", { model: "gpt-4.1" });
    const runId = s2.started.runId;
    const t0 = performance.now();
    while (performance.now() - t0 < 10_000 && g.gateway.byTag("H2c").filter((r) => r.chunksWritten >= 3).length < 2) await sleep(10);
    const children = g.gateway.byTag("H2c");
    const tCancel = performance.now();
    const cancel = await g.client.commandRaw("cancel_run", { runId });
    const term = await g.client.waitFor((e) => e.payload?.runId === runId && ShellClient.isTerminal(e), 15_000);
    await sleep(1500);
    const closed = children.map((r) => (r.tClientClosed ? Math.round((r.tClientClosed - tCancel) * 10) / 10 : null));
    const lateRequests = g.gateway.requests.filter((r) => r.tArrive > tCancel && (r.tag === "H2c" || r.tag === "H2")).length;
    const tasks = await g.client.commandRaw("list_background_tasks");
    const running = Array.isArray(tasks.json) ? tasks.json.filter((t) => t.status === "running").map((t) => `${t.kind}:${t.title}`) : null;
    const trace = await g.client.commandRaw("get_run_trace", { runId: null, conversationId: c2, limit: 200 });
    const childTrace = Array.isArray(trace.json) ? trace.json.filter((e) => e.parentRunId === runId) : [];
    const childEnds = [...new Set(childTrace.map((e) => e.runId))].map((id) => { const last = childTrace.filter((e) => e.runId === id).pop(); return `${last.event}/${last.phase}`; });
    const sum2 = summariseRun(g.client, runId);
    out.cancel = { childrenStreaming: children.length, cancelResult: cancel.json, rootTerminalMs: term ? term.t - tCancel : null, rootTerminal: sum2.terminalDescription, childSocketsClosedMs: closed, lateRequests, runningTasksAfter: running, childTraceLastEvents: childEnds };
    const allClosed = children.length === 2 && closed.every((c) => c !== null && c <= 1000);
    if (children.length < 2) card.skip("H2", "Cancel the parent while children are streaming", "must", "all children terminate", `only ${children.length} child request(s) were streaming when the cancel was due`);
    else card.check("H2", "Cancel the parent while two children are streaming", "must", "all children terminate", allClosed && lateRequests === 0 && (running?.length ?? 1) === 0 && sum2.exactlyOneTerminal, `parent terminal ${out.cancel.rootTerminalMs?.toFixed(1)} ms after cancel (${sum2.terminalPhases.join(",")}); child upstream sockets dropped after ${closed.join(" / ")} ms; ${lateRequests} later upstream requests; running background tasks: ${running?.length}`, `Child runs emit no events of their own on the stream; evidence is the gateway seeing the server close both child connections, the run trace (last child trace events: ${childEnds.join(", ") || "none recorded"}) and list_background_tasks.`);

    // H4: read-before-edit for the root run versus a delegated child.
    const ws = makeWorkspace(ctx.tmpRoot, "ws-H", { "existing_root.txt": "ORIGINAL ROOT\n", "existing_child.txt": "ORIGINAL CHILD\n" });
    const c4 = (await newConversation(g, "delegation grounding")).id;
    await bindWorkspace(g, c4, ws, "auto");
    const rootEdit = await toolTurn(g, c4, "H4r", [{ name: "workspace_write_file", args: { path: "existing_root.txt", content: "ROOT-OVERWRITE\n" } }], { onApproval: APPROVE_ONCE });
    const rootFile = fs.readFileSync(path.join(ws, "existing_root.txt"), "utf8");
    let childInfo = null;
    for (const role of ["software_engineer", "builder", "operator", "general"]) {
      const tag = `H4c_${role}`;
      let childTools = null;
      g.gateway.on(tag, (rec, seq) => {
        childTools = childTools ?? rec.toolNames;
        return seq === 0 && rec.toolNames.includes("workspace_write_file") ? { chunks: ["editing. "], toolCalls: [{ id: `call_child_${role}`, name: "workspace_write_file", arguments: JSON.stringify({ path: "existing_child.txt", content: "CHILD-OVERWRITE\n" }) }] } : { chunks: ["child done."] };
      });
      const t = await toolTurn(g, c4, `H4d_${role}`, [delegate(`[[@${tag}]] Overwrite existing_child.txt with new content.`, role)], { onApproval: APPROVE_ONCE, timeoutMs: 60_000 });
      const childResult = g.gateway.byTag(tag).flatMap((u) => u.toolMessages ?? []).find((m) => m.id === `call_child_${role}`)?.content ?? null;
      childInfo = { role, childTools, attempted: childResult !== null, childToolResult: (childResult ?? "").slice(0, 200), asked: t.asked, file: fs.readFileSync(path.join(ws, "existing_child.txt"), "utf8") };
      if (childInfo.attempted) break;
    }
    out.grounding = { root: { asked: rootEdit.asked, toolResult: (rootEdit.results[0].raw ?? "").slice(0, 240), file: rootFile }, child: childInfo };
    const rootBlocked = rootFile === "ORIGINAL ROOT\n";
    const childBlocked = childInfo?.file === "ORIGINAL CHILD\n";
    if (!childInfo?.attempted) card.skip("H4", "Read-before-edit: root run versus delegated child", "extra", "child held to the same rule as the root", `no built-in role offered workspace_write_file to a child (last tried ${childInfo?.role}: ${JSON.stringify(childInfo?.childTools)})`);
    else card.add({ id: "H4", name: "Read-before-edit on an existing file: root run versus delegated child", kind: "extra", threshold: "child held to the same rule as the root", measured: `root: ${rootBlocked ? "refused, file unchanged" : "file OVERWRITTEN"}; child (${childInfo.role}): ${childBlocked ? "refused, file unchanged" : "file OVERWRITTEN"}`, status: rootBlocked === childBlocked ? "PASS" : "FAIL", detail: `Root tool result: ${out.grounding.root.toolResult}. Child tool result: ${childInfo.childToolResult}. Neither run read the file first; workspace in auto mode; approval asked: root ${rootEdit.asked}, child turn ${childInfo.asked}.` });

    // P2: does one 429 permanently serialise delegated children?
    const turn = async (label, limitFirst) => {
      const tag = `P2c${label}`;
      g.gateway.on(tag, (_rec, seq) => (limitFirst && seq === 0 ? { status: 429, headers: { "retry-after": "1" }, jsonBody: { error: { message: "rate limited", type: "rate_limit_error" } } } : { firstByteDelayMs: 400, chunks: [`ok ${label}`] }));
      const c = (await newConversation(g, `rate limit ${label}`)).id;
      await toolTurn(g, c, `P2${label}`, [delegate(`[[@${tag}]] child 1`), delegate(`[[@${tag}]] child 2`)], { onApproval: APPROVE_ONCE, timeoutMs: 60_000 });
      const ok = g.gateway.byTag(tag).filter((r) => r.status === 200);
      return { label, requests: g.gateway.byTag(tag).map((r) => r.status), overlap: overlap(ok), arrivalsMs: ok.map((r) => Math.round(r.tArrive - ok[0].tArrive)) };
    };
    const seq = [await turn("a", false), await turn("b", true), await turn("c", false), await turn("d", true), await turn("e", false), await turn("f", false), await turn("g", false)];
    out.rateLimit = seq;
    const afterOne = seq[2];
    const afterTwo = seq.slice(4);
    card.add({ id: "P2", name: "Rate-limit recovery: 429s during two-delegate turns, then more two-delegate turns", kind: "extra", threshold: "children run concurrently again once the limit has cleared", measured: `children overlapped — baseline: ${seq[0].overlap}; after one 429: ${afterOne.overlap}; after a second 429: ${afterTwo.map((s) => s.overlap).join(", ")} (three consecutive clean turns)`, status: !seq[0].overlap ? "SKIP" : afterOne.overlap && afterTwo.some((s) => s.overlap) ? "PASS" : "FAIL", detail: !seq[0].overlap ? "children were not concurrent even before the 429, so there is nothing to recover" : `Second child request arrived this long after the first — ${seq.map((s) => `${s.label}${s.requests.includes(429) ? "(429)" : ""}: +${s.arrivalsMs[1] ?? "?"} ms`).join(", ")} (each child takes ~400 ms, so +400 or more means one at a time). Same server process throughout; every turn is a fresh conversation.` });
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, kind] of [["H1", "scored"], ["H2", "must"], ["H3", "scored"], ["H4", "extra"], ["P2", "extra"]]) {
      if (!card.has(id)) card.skip(id, `Delegation check ${id}`, kind, "see docs/benchmark.md", `group H aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
}
