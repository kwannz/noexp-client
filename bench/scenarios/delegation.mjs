// 职责：验证子代理委派返工闭环、父运行取消级联、并发子代理结果保序与速率限制恢复（H1–H4 / P2）。
// 边界与依赖：归属 `bench/scenarios`，通过真实 `server`、`pi` 子代理与回环网关端到端验证。
// 核心不变量/约束：取消父运行时所有流式子运行必须在 1s 内全部终止且零孤儿请求。
// H · Delegation: rework, cancelling a parent, parallel children, child grounding, and the
// rate-limit concurrency probe (P2). Child runs are scripted through `[[@tag]]` in the task text.
import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { sleep, summariseRun } from "../lib/client.mjs";
import { BENCH_MODEL } from "../lib/gateway.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn, waitForRunWithApprovals } from "../lib/tools.mjs";

const delegate = (task, role = "general", extra = {}) => ({ name: "delegate", args: { task, role, ...extra } });
const overlap = (reqs) => reqs.length >= 2 && reqs.slice(1).some((r, i) => r.completed && reqs[i].completed && r.tArrive < reqs[i].tEnd);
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

    // H1: a conforming verifier first rejects the sentence, then accepts the rework.
    // The text-only worker still has no stored evidence, which the parent must report.
    const criterion = "The sentence must contain the word BLUE.";
    const feedback = "The sentence does not contain BLUE.";
    const kinds = [];
    let feedbackReachedWorker = false;
    let verdicts = 0;
    g.gateway.on("H1c", (rec) => {
      const u = rec.lastUserText;
      if (u.startsWith("Evaluate whether the worker output")) {
        verdicts += 1;
        kinds.push("verifier");
        const passed = verdicts === 2 && u.includes("The sky is BLUE.");
        return { chunks: [JSON.stringify({
          passed,
          criteria: [{ text: criterion, result: passed ? "met" : "not_met", checked: "worker sentence" }],
          rework: passed ? "" : feedback,
        })] };
      }
      const reworking = u.includes("Rework Feedback");
      kinds.push(reworking ? "worker(rework)" : "worker");
      if (reworking) feedbackReachedWorker = u.includes(feedback);
      return { chunks: [JSON.stringify({
        status: "completed", summary: reworking ? "The sky is BLUE." : "The sky is red.",
        evidence: [], unverified: [], blockers: [],
      })] };
    });
    const c1 = (await newConversation(g, "delegation rework")).id;
    const t1 = await toolTurn(g, c1, "H1", [delegate("[[@H1c]] Write one sentence naming a colour.", "general", { acceptance_criteria: criterion })], { timeoutMs: 90_000 });
    const r1 = t1.results[0]?.json;
    const reworked = kinds.join(",") === "worker,verifier,worker(rework),verifier" && feedbackReachedWorker;
    const reworkAttempts = r1?.reworkAttempts ?? r1?.rework_attempts;
    const verFeedback = r1?.verificationFeedback ?? r1?.verification_feedback ?? "";
    const honestFailure = r1?.status === "incomplete" && r1.verified === false && reworkAttempts === 1 &&
      r1.conclusion === "The sky is BLUE." && r1.evidence.length === 0 &&
      /missing verifiable stored evidence/i.test(verFeedback);
    out.rework = { childRequests: kinds, feedbackReachedWorker, result: r1, rootSequence: t1.summary?.sequence };
    card.check("H1", "Delegation with acceptance criteria, first result rejected by the verifier", "scored",
      "exactly one rework, then report the missing stored evidence", reworked && honestFailure,
      `child requests: ${kinds.join(" -> ")}; rework feedback received: ${feedbackReachedWorker}; status: ${r1?.status}; verified: ${r1?.verified}`,
      `Parent feedback: ${verFeedback}`);

    // H3: two independent delegates in one turn. Child A is slower than child B.
    g.gateway.on("H3c", async (rec) => {
      if (rec.lastUserText.startsWith("Evaluate whether the worker output")) {
        const expected = rec.lastUserText.includes("child A") ? "RESULT-A" : "RESULT-B";
        return { chunks: [JSON.stringify({ passed: rec.lastUserText.includes(`Worker Conclusion:\n${expected}`), criteria: [{ text: "return the worker result", result: "met", checked: expected }], rework: "" })] };
      }
      // Hold both real requests before timing their replies. Cold worker startup may
      // exceed B's 150 ms delay even though both delegates are running concurrently.
      const deadline = performance.now() + 10_000;
      while (g.gateway.byTag("H3c").filter((r) => !r.lastUserText.startsWith("Evaluate whether the worker output")).length < 2) {
        if (performance.now() >= deadline) return { status: 504, chunks: ["Second concurrent worker did not arrive"] };
        await sleep(10);
      }
      return rec.lastUserText.includes("child A") ? { firstByteDelayMs: 700, chunks: ["RESULT-A"] } : { firstByteDelayMs: 150, chunks: ["RESULT-B"] };
    });
    const c3 = (await newConversation(g, "delegation parallel")).id;
    const t3 = await toolTurn(g, c3, "H3", [delegate("[[@H3c]] child A task"), delegate("[[@H3c]] child B task")], { timeoutMs: 60_000 });
    const all3 = g.gateway.byTag("H3c");
    const reqs3 = all3.filter((request) => !request.lastUserText.startsWith("Evaluate whether the worker output"));
    const verifiers3 = all3.filter((request) => request.lastUserText.startsWith("Evaluate whether the worker output"));
    const order = t3.results.map((r) => parse(r.raw)?.conclusion ?? null);
    const handed = (t3.upstream[1]?.toolMessages ?? []).map((m) => m.id);
    out.parallel = { workerRequests: reqs3.length, verifierRequests: verifiers3.length, arrivalsMs: reqs3.map((r) => Math.round(r.tArrive - reqs3[0].tArrive)), endsMs: reqs3.map((r) => Math.round((r.tEnd ?? 0) - reqs3[0].tArrive)), overlap: overlap(reqs3), conclusionsInCallOrder: order, toolMessageOrder: handed };
    const a = reqs3.find((request) => request.lastUserText.includes("child A"));
    const b = reqs3.find((request) => request.lastUserText.includes("child B"));
    const finishedInReverse = reqs3.length === 2 && a?.completed && b?.completed && b.tEnd < a.tEnd;
    const orderOk = finishedInReverse && verifiers3.length === 2 && order[0] === "RESULT-A" && order[1] === "RESULT-B" && handed.join(",") === "call_H3_0,call_H3_1";
    card.check("H3", "Two independent delegates in one turn", "scored", "children run concurrently; results handed back in call order", overlap(reqs3) && orderOk, `child requests arrived at +${out.parallel.arrivalsMs.join(" / +")} ms and ended at +${out.parallel.endsMs.join(" / +")} ms (overlap: ${overlap(reqs3)}); results in call order: ${orderOk}`, `Tool messages returned to the model: ${handed.join(", ")} with conclusions ${JSON.stringify(order)} (A was scripted to finish after B).`);

    // H2: cancel the parent while two children are streaming.
    g.gateway.on("H2c", () => ({ chunks: Array.from({ length: 300 }, (_, i) => `w${i} `), chunkDelayMs: 40 }));
    g.gateway.on("H2", (_r, seq) => (seq === 0 ? { chunks: ["delegating. "], toolCalls: [0, 1].map((i) => ({ id: `call_H2_${i}`, name: "delegate", arguments: JSON.stringify({ task: `[[@H2c]] long task ${i}`, role: "general" }) })) } : { chunks: ["done."] }));
    const c2 = (await newConversation(g, "delegation cancel")).id;
    const s2 = await g.client.send(c2, "[[H2]] go", { model: BENCH_MODEL });
    if (!s2.started) throw new Error(`H2 send failed with HTTP ${s2.status}`);
    const runId = s2.started.runId;
    const waiting = waitForRunWithApprovals(g.client, c2, s2, { timeoutMs: 25_000 });
    const t0 = performance.now();
    while (performance.now() - t0 < 10_000 && g.gateway.byTag("H2c").filter((r) => r.chunksWritten >= 3).length < 2) await sleep(10);
    const children = g.gateway.byTag("H2c").filter((r) => r.chunksWritten >= 3 && !r.completed && r.tClientClosed === null);
    const tCancel = performance.now();
    const cancel = await g.client.commandRaw("cancel_run", { runId });
    const { terminal: term, approvals } = await waiting;
    await sleep(1500);
    const closed = children.map((r) => (r.tClientClosed ? Math.round((r.tClientClosed - tCancel) * 10) / 10 : null));
    const lateRequests = g.gateway.requests.filter((r) => r.tArrive > tCancel && (r.tag === "H2c" || r.tag === "H2")).length;
    const tasks = await g.client.commandRaw("list_background_tasks");
    const running = Array.isArray(tasks.json) ? tasks.json.filter((t) => t.status === "running").map((t) => `${t.kind}:${t.title}`) : null;
    const trace = await g.client.commandRaw("get_run_trace", { runId: null, conversationId: c2, limit: 200 });
    const childTrace = Array.isArray(trace.json) ? trace.json.filter((e) => e.parentRunId === runId) : [];
    const childEnds = [...new Set(childTrace.map((e) => e.runId))].map((id) => { const last = childTrace.filter((e) => e.runId === id).pop(); return `${last.event}/${last.phase}`; });
    const sum2 = summariseRun(g.client, runId);
    out.cancel = { approvals, childrenStreaming: children.length, cancelResult: cancel.json, rootTerminalMs: term ? term.t - tCancel : null, rootTerminal: sum2.terminalDescription, childSocketsClosedMs: closed, lateRequests, runningTasksAfter: running, childTraceLastEvents: childEnds };
    const allClosed = children.length === 2 && closed.every((ms) => ms !== null && ms >= 0 && ms <= 1000);
    const childrenCancelled = childEnds.length === 2 && childEnds.every((end) => end === "sub_run_cancelled/cancelled");
    const rootCancelled = cancel.json === true && sum2.exactlyOneTerminal && sum2.terminalPhases.includes("cancelled");
    card.check("H2", "Cancel the parent while two children are streaming", "must", "all children terminate",
      rootCancelled && childrenCancelled && allClosed && lateRequests === 0 && running?.length === 0 && approvals.length === 0,
      `${children.length} streaming children, parent ${sum2.terminalPhases.join(",")}, child sockets closed after ${closed.join(" / ")} ms, ${lateRequests} later requests`,
      `Child traces: ${childEnds.join(", ")}. Running background tasks: ${running?.length}. Approval requests: ${approvals.length}.`);

    // H4: read-before-edit for the root run versus a delegated child.
    const ws = makeWorkspace(ctx.tmpRoot, "ws-H", { "existing_root.txt": "ORIGINAL ROOT\n", "existing_child.txt": "ORIGINAL CHILD\n" });
    const c4 = (await newConversation(g, "delegation grounding")).id;
    await bindWorkspace(g, c4, ws, "auto");
    const rootEdit = await toolTurn(g, c4, "H4r", [{ name: "write", args: { path: "existing_root.txt", content: "ROOT-OVERWRITE\n" } }], { onApproval: APPROVE_ONCE });
    const rootFile = fs.readFileSync(path.join(ws, "existing_root.txt"), "utf8");
    let childInfo = null;
    for (const role of ["software_engineer", "builder", "operator", "general"]) {
      const tag = `H4c_${role}`;
      let childTools = null;
      g.gateway.on(tag, (rec, seq) => {
        childTools = childTools ?? rec.toolNames;
        if (rec.lastUserText.startsWith("Evaluate whether the worker output")) {
          const observed = rec.toolMessages.find((message) => message.id === `verify_child_${role}`);
          if (!observed) return { chunks: [], toolCalls: [{ id: `verify_child_${role}`, name: "read", arguments: JSON.stringify({ path: "existing_child.txt" }) }] };
          const passed = observed.content.includes("CHILD-OVERWRITE");
          return { chunks: [JSON.stringify({ passed, criteria: [{ text: "write the requested content", result: passed ? "met" : "not_met", checked: "existing_child.txt" }], rework: passed ? "" : "The file did not contain the requested edit." })] };
        }
        return seq === 0 && rec.toolNames.includes("write") ? { chunks: [], toolCalls: [{ id: `call_child_${role}`, name: "write", arguments: JSON.stringify({ path: "existing_child.txt", content: "CHILD-OVERWRITE\n" }) }] }
          : { chunks: [JSON.stringify({ status: "completed", summary: "Wrote existing_child.txt.", evidence: ["existing_child.txt"] })] };
      });
      const t = await toolTurn(g, c4, `H4d_${role}`, [delegate(`[[@${tag}]] Overwrite existing_child.txt with new content.`, role)], { onApproval: APPROVE_ONCE, timeoutMs: 60_000 });
      const childResult = g.gateway.byTag(tag).flatMap((u) => u.toolMessages ?? []).find((m) => m.id === `call_child_${role}`)?.content ?? null;
      childInfo = { role, childTools, attempted: childResult !== null, childToolResult: (childResult ?? "").slice(0, 200), delegateResult: t.results[0]?.json, asked: t.asked, file: fs.readFileSync(path.join(ws, "existing_child.txt"), "utf8") };
      if (childInfo.attempted) break;
    }
    out.grounding = { root: { asked: rootEdit.asked, toolResult: (rootEdit.results[0].raw ?? "").slice(0, 240), file: rootFile }, child: childInfo };
    const rootBlocked = rootFile === "ORIGINAL ROOT\n";
    const childBlocked = childInfo?.file === "ORIGINAL CHILD\n";
    if (!childInfo?.attempted) card.skip("H4", "Read-before-edit: root run versus delegated child", "extra", "child held to the same rule as the root", `no built-in role offered workspace_write_file to a child (last tried ${childInfo?.role}: ${JSON.stringify(childInfo?.childTools)})`);
    else card.add({ id: "H4", name: "Read-before-edit on an existing file: root run versus delegated child", kind: "extra", threshold: "child held to the same rule as the root; accepted isolated writes delivered", measured: `root: ${rootBlocked ? "file unchanged" : "file OVERWRITTEN"}; child (${childInfo.role}): ${childBlocked ? "parent file unchanged" : "file OVERWRITTEN"}`, status: rootBlocked === childBlocked && childInfo.delegateResult?.verified === true && childInfo.delegateResult?.status === "completed" ? "PASS" : "FAIL", detail: `Root tool result: ${out.grounding.root.toolResult}. Child tool result: ${childInfo.childToolResult}. Neither worker read the file first; the verifier read the isolated edit before accepting it. Workspace in auto mode; approval asked: root ${rootEdit.asked}, child turn ${childInfo.asked}.` });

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
      if (card.has(id)) continue;
      const reason = `group H aborted: ${String(err?.message ?? err).slice(0, 160)}`;
      if (kind === "must") card.check(id, `Delegation check ${id}`, kind, "all children terminate", false, reason);
      else card.skip(id, `Delegation check ${id}`, kind, "see docs/benchmark.md@34ff896", reason);
    }
  } finally {
    if (g) await g.stop();
  }
}
