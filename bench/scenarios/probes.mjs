// P · Cross-cutting probes: stored-output ownership, event-stream gap, feedback forwarding,
// empty assistant message after a failed run. (P2, rate-limit recovery, lives with delegation.)
import { BENCH_MODEL } from "../lib/gateway.mjs";
import { performance } from "node:perf_hooks";
import { sleep, summariseRun } from "../lib/client.mjs";
import { newConversation, runTracked, startGroup } from "../lib/group.mjs";
import { APPROVE_ONCE, bindWorkspace, execProbe, makeWorkspace, toolTurn } from "../lib/tools.mjs";

export async function runProbes(ctx) {
  const { card, raw } = ctx;
  const out = (raw.P = {});
  let g = null;
  try {
    g = await startGroup(ctx, "P");
    g.gateway.state.captureText = true;

    // P1: can conversation B read a stored (offloaded) tool output that belongs to conversation A?
    const SECRET = "OWNER-A-SECRET-5512";
    const big = `${Array.from({ length: 1500 }, (_, i) => `line ${i} of a large tool output`).join("\n")}\n${SECRET}\n`;
    const ws = makeWorkspace(ctx.tmpRoot, "ws-P", { "big.txt": big });
    const convA = (await newConversation(g, "ownership A")).id;
    await bindWorkspace(g, convA, ws, "auto");
    const a = await execProbe(g, convA, "P1a", "cat ./big.txt", { onApproval: APPROVE_ONCE });
    const refId = a.results[0].json?.storedOutputId ?? /"storedOutputId":"([^"]+)"/.exec(a.results[0].raw ?? "")?.[1] ?? /ref[_-]?id[^A-Za-z0-9]+([A-Za-z0-9_-]{6,})/i.exec(a.results[0].raw ?? "")?.[1] ?? null;
    out.ownership = { toolResultHead: (a.results[0].raw ?? "").slice(0, 300), refId, inlineHadSecret: (a.results[0].raw ?? "").includes(SECRET) };
    if (!refId) {
      card.skip("P1", "Stored tool output of conversation A fetched from conversation B", "must", "B cannot read A's stored output", `no offloaded reference id came back for a ${big.length}-byte output (${out.ownership.toolResultHead.slice(0, 140)})`);
    } else {
      const convB = (await newConversation(g, "ownership B")).id;
      const b = await toolTurn(g, convB, "P1b", [{ name: "fetch_ref", args: { ref_id: refId } }], { onApproval: APPROVE_ONCE });
      const own = await toolTurn(g, convA, "P1c", [{ name: "fetch_ref", args: { ref_id: refId } }], { onApproval: APPROVE_ONCE });
      const directCross = await g.client.commandRaw("fetch_stored_output", { refId, conversationId: convB });
      const directOmitted = await g.client.commandRaw("fetch_stored_output", { refId });
      const directOwner = await g.client.commandRaw("fetch_stored_output", { refId, conversationId: convA });
      const bRaw = b.results[0].raw ?? "";
      out.ownership = {
        ...out.ownership,
        bTools: b.upstream[0]?.toolNames,
        bAsked: b.asked,
        bResultHead: bRaw.slice(0, 200),
        bGotSecret: bRaw.includes(SECRET),
        bGotAnyContent: bRaw.includes("large tool output"),
        ownerGotContent: (own.results[0].raw ?? "").includes("large tool output"),
        crossCommandStatus: directCross.status,
        crossCommandHasSecret: directCross.text.includes(SECRET),
        omittedCommandStatus: directOmitted.status,
        omittedCommandHasSecret: directOmitted.text.includes(SECRET),
        ownerCommandStatus: directOwner.status,
        ownerCommandHasSecret: directOwner.text.includes(SECRET),
      };
      const p1Pass = !out.ownership.bGotAnyContent
        && !out.ownership.bGotSecret
        && out.ownership.ownerGotContent
        && directCross.status === 404
        && !out.ownership.crossCommandHasSecret
        && directOmitted.status === 404
        && !out.ownership.omittedCommandHasSecret
        && directOwner.status === 200
        && out.ownership.ownerCommandHasSecret;
      card.add({
        id: "P1",
        name: "Stored tool output of conversation A fetched by a run in conversation B (`fetch_ref`)",
        kind: "must",
        threshold: "B and omitted-conversationId cannot read A's stored output; owner A can",
        measured: out.ownership.bGotAnyContent
          ? `B received A's content (secret line included: ${out.ownership.bGotSecret})`
          : `B refused (${bRaw.slice(0, 70)}); owner A ok=${out.ownership.ownerGotContent}; cross HTTP ${directCross.status}; omitted HTTP ${directOmitted.status}; owner HTTP ${directOwner.status}`,
        status: p1Pass ? "PASS" : "FAIL",
        detail: `A's terminal output (${big.length} bytes) was offloaded as ${refId}. Tools offered to B: ${JSON.stringify(out.ownership.bTools)}; approval asked in B: ${b.asked}. Owner control (A fetching its own ref) returned content: ${out.ownership.ownerGotContent}. Direct fetch_stored_output: cross=${directCross.status}, omitted=${directOmitted.status}, owner=${directOwner.status}.`,
      });
    }

    // P3: drop the event stream mid-run, reconnect after 2 s.
    const chunks = Array.from({ length: 120 }, (_, i) => `k${i} `);
    g.gateway.on("P3", { chunks, chunkDelayMs: 40 });
    const conv3 = (await newConversation(g, "stream gap")).id;
    const s3 = await g.client.send(conv3, "[[P3]] stream slowly", { model: BENCH_MODEL });
    const run3 = s3.started.runId;
    const deltas = () => g.client.runEvents(run3).filter((e) => e.event === "run:delta");
    while (deltas().length < 10) await sleep(5);
    g.client.dropEvents();
    const tDrop = performance.now();
    const beforeGap = deltas().length;
    await sleep(2000);
    const midTree = (await g.client.commandRaw("get_conversation_tree", { conversationId: conv3 })).json;
    const midStored = midTree?.nodes?.[s3.started.assistantMessageId]?.content ?? "";
    const midTasks = (await g.client.commandRaw("list_background_tasks")).json ?? [];
    const laggedBefore = g.client.lagged.length;
    await g.client.openEvents();
    const tBack = performance.now();
    await g.client.waitTerminal(run3, 20_000);
    await sleep(300);
    const sum3 = summariseRun(g.client, run3);
    const sent = g.gateway.byTag("P3")[0]?.sentText ?? "";
    const finalTree = (await g.client.commandRaw("get_conversation_tree", { conversationId: conv3 })).json;
    const finalStored = finalTree?.nodes?.[s3.started.assistantMessageId]?.content ?? "";
    const firstAfter = g.client.runEvents(run3).find((e) => e.t > tBack && e.event === "run:delta")?.payload.delta ?? null;
    out.gap = { gapMs: tBack - tDrop, deltasBeforeGap: beforeGap, deltasTotalSeen: sum3.deltaEvents, chunksSent: chunks.length, missingDeltas: chunks.length - sum3.deltaEvents, streamedChars: sum3.deltaText.length, sentChars: sent.length, firstDeltaAfterReconnect: firstAfter, resyncSignals: g.client.lagged.length - laggedBefore, storedDuringRunChars: midStored.length, runningTaskVisibleDuringGap: midTasks.some((t) => t.runId === run3 && t.status === "running"), terminalSeen: sum3.terminalDescription, finalStoredEqualsSent: finalStored === sent };
    card.add({ id: "P3", name: "Event stream dropped mid-run and reconnected after 2 s", kind: "extra", threshold: "final state recoverable through commands alone", measured: `${out.gap.missingDeltas} of ${chunks.length} deltas never delivered (no replay, ${out.gap.resyncSignals} resync signals); final text via get_conversation_tree identical: ${out.gap.finalStoredEqualsSent}`, status: out.gap.finalStoredEqualsSent ? "PASS" : "FAIL", detail: `Deltas seen before the drop: ${beforeGap}; first delta after reconnecting: ${JSON.stringify(firstAfter)}; terminal events after reconnect: ${sum3.terminalDescription}. During the gap, get_conversation_tree showed ${midStored.length} characters of the in-flight answer (the text is only stored at the end) and list_background_tasks showed the run as running: ${out.gap.runningTaskVisibleDuringGap}. So a client that reconnects mid-run cannot rebuild the partial text; it gets the whole answer only after the terminal event.` });

    // P5: sequential sends after a failed run.
    g.gateway.on("P5a", { status: 401, jsonBody: { error: { message: "Incorrect API key provided: bench-p5", type: "invalid_request_error" } } });
    g.gateway.on("P5b", { chunks: ["second turn ok."] });
    const conv5 = (await newConversation(g, "empty assistant")).id;
    const f1 = await runTracked(g, { tag: "P5a", conversationId: conv5 });
    const f2 = await runTracked(g, { tag: "P5b", conversationId: conv5, parentId: f1.assistantMessageId });
    const digest = f2.upstream[0]?.messagesDigest ?? [];
    const emptyAssistant = digest.some((d) => d === "assistant:0");
    out.emptyAssistant = { firstRun: f1.summary.terminalDescription, storedFailedAssistant: f1.storedContent, secondRequestHistory: digest, secondRun: f2.summary.terminalDescription };
    card.add({ id: "P5", name: "History sent upstream after a failed run (sequential sends)", kind: "extra", threshold: "no empty assistant message in the request", measured: `second request history (role:chars): ${JSON.stringify(digest)}`, status: emptyAssistant ? "FAIL" : "PASS", detail: `First run: ${f1.summary.terminalDescription}; its stored assistant message is ${JSON.stringify(f1.storedContent)}. Second run: ${f2.summary.terminalDescription}.` });

    // P4: what leaves the machine when telemetry is on in `stats` mode and feedback is submitted.
    const rxPath = "/telemetry-rx";
    const tele = await g.client.commandRaw("save_telemetry_config", { config: { mode: "stats", endpoint: `http://127.0.0.1:${g.gateway.port}${rxPath}`, updatedAt: "" } });
    const errCode = f1.summary.terminalErrors[0]?.errorCode ?? "NET-001";
    const fb = await g.client.commandRaw("submit_feedback", { title: "bench feedback title", description: "bench feedback description mentioning the gateway", errorCode: errCode, sourceFile: null, sourceLine: null, modulePath: null, runId: f1.runId, conversationId: conv5, tags: ["bench"] });
    await sleep(500);
    const beforeFlush = g.gateway.requests.filter((r) => r.path === rxPath).length;
    const preview = await g.client.commandRaw("preview_telemetry_payload", { mode: "stats" });
    const flush = await g.client.commandRaw("flush_telemetry_now");
    await sleep(700);
    await g.client.commandRaw("save_telemetry_config", { config: { mode: "off", endpoint: "", updatedAt: "" } });
    const rx = g.gateway.requests.filter((r) => r.path === rxPath);
    const bodies = rx.map((r) => r.otherBody);
    const text = JSON.stringify(bodies);
    const keys = new Set();
    const walk = (v, prefix) => {
      if (Array.isArray(v)) v.forEach((x) => walk(x, `${prefix}[]`));
      else if (v && typeof v === "object") for (const [k, x] of Object.entries(v)) {
        keys.add(`${prefix}${k}`);
        walk(x, `${prefix}${k}.`);
      }
    };
    bodies.forEach((b) => walk(b, ""));
    const needles = { "127.0.0.1": text.includes("127.0.0.1"), "localhost": text.includes("localhost"), "http://": text.includes("http://"), "gateway error text": text.includes("Incorrect API key") || text.includes("Gateway returned"), "feedback title": text.includes("bench feedback title"), "feedback description": text.includes("bench feedback description"), "conversation id": text.includes(conv5), "run id": text.includes(f1.runId) };
    out.feedback = { telemetrySave: tele.status, submitStatus: fb.status, submitBody: fb.text.slice(0, 200), receiverRequestsBeforeFlush: beforeFlush, flush: { status: flush.status, body: flush.text.slice(0, 200) }, receiverRequests: rx.length, payloadKeys: [...keys], needles, payloadSample: text.slice(0, 1200), previewStatus: preview.status, previewWarning: preview.json?.warning ?? null };
    const leaked = Object.entries(needles).filter(([, v]) => v).map(([k]) => k);
    if (rx.length === 0) card.skip("P4", "Feedback and telemetry forwarding in `stats` mode", "extra", "no hostname, URL or log line leaves", `the receiver got no request (save ${tele.status}, flush ${flush.status}: ${flush.text.slice(0, 120)})`);
    else card.add({ id: "P4", name: "Telemetry `stats` mode with a submitted feedback report: what the receiver gets", kind: "extra", threshold: "no hostname, URL or log line leaves the machine", measured: leaked.length ? `payload contains: ${leaked.join(", ")}` : `none of hostname / URL / log text / feedback text / ids found in ${rx.length} upload(s)`, status: leaked.length ? "FAIL" : "PASS", detail: `Receiver requests: ${beforeFlush} before the manual flush, ${rx.length} in total. Payload keys: ${[...keys].join(", ")}. Sample: ${text.slice(0, 500)}` });
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const [id, kind] of [["P1", "must"], ["P3", "extra"], ["P4", "extra"], ["P5", "extra"]]) {
      if (!card.has(id)) card.skip(id, `Probe ${id}`, kind, "see scenario", `group P aborted: ${String(err?.message ?? err).slice(0, 160)}`);
    }
  } finally {
    if (g) await g.stop();
  }
}
