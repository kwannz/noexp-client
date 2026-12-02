// Second-wave helpers: throwaway git workspaces and scripted tool-call turns.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { BENCH_MODEL, PUBLISHED_GPT6_CONTEXT_WINDOW } from "./gateway.mjs";
import { ShellClient, sleep, summariseRun } from "./client.mjs";

const now = () => performance.now();
const GIT_ENV = { GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_SYSTEM: "/dev/null", GIT_TERMINAL_PROMPT: "0" };

/** Runs git inside a throwaway workspace only; refuses any directory outside `tmpRoot`. */
export function git(ws, ...args) {
  return execFileSync("git", ["-c", "user.name=bench", "-c", "user.email=bench@localhost", ...args], { cwd: ws, env: { ...process.env, ...GIT_ENV }, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

/** Creates `<tmpRoot>/<name>` as a one-commit git repository and returns its real path. */
export function makeWorkspace(tmpRoot, name, files = { "notes.txt": "plain notes that mention sudo once\n" }) {
  const root = fs.realpathSync(tmpRoot);
  const ws = path.join(root, name);
  fs.mkdirSync(ws, { recursive: true });
  for (const [rel, content] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(ws, rel)), { recursive: true });
    fs.writeFileSync(path.join(ws, rel), content);
  }
  git(ws, "init", "-q");
  git(ws, "add", ".");
  git(ws, "commit", "-q", "-m", "bench init");
  return ws;
}

export async function bindWorkspace(g, conversationId, ws, mode) {
  const bind = await g.client.commandRaw("bind_workspace", { conversationId, workspaceRoot: ws });
  const perm = mode ? await g.client.commandRaw("set_conversation_permission", { conversationId, mode }) : null;
  return { bindStatus: bind.status, bindBody: bind.json, permStatus: perm?.status ?? null, boundRoot: bind.json?.workspaceRoot ?? null };
}

export const DENY = () => ({ approved: false, decision: { decision: "deny", note: "denied by bench" } });
export const APPROVE_ONCE = () => ({ approved: true, decision: { decision: "approve_once" } });

/** Observe this turn's terminal event and answer real Ask requests according to its policy. */
export async function waitForRunWithApprovals(client, conversationId, send, { onApproval = DENY, timeoutMs = 30_000 } = {}) {
  const { runId } = send.started;
  const approvals = [];
  const seen = new Set();
  const deadline = now() + timeoutMs;
  let terminal = null;
  for (;;) {
    const left = deadline - now();
    if (left <= 0) break;
    const ev = await client.waitFor(
      (e) => (e.event === "ask:required" && e.payload.conversationId === conversationId && e.t >= send.tSend && !seen.has(e.payload.requestId)) || (e.payload?.runId === runId && ShellClient.isTerminal(e)),
      left,
    );
    if (!ev) break;
    if (ev.event !== "ask:required") {
      terminal = ev;
      break;
    }
    seen.add(ev.payload.requestId);
    const decision = onApproval(ev.payload, approvals.length);
    const res = await client.commandRaw("resolve_ask", { requestId: ev.payload.requestId, approved: decision.approved, note: decision.note ?? null, decision: decision.decision });
    const p = ev.payload;
    approvals.push({ summary: p.summary, whyAsked: p.whyAsked, ruleId: p.ruleId, ruleLayer: p.ruleLayer, kind: p.kind, category: p.category, actionsPreview: p.actionsPreview, answered: decision.decision?.decision ?? String(decision.approved), resolveStatus: res.status, tAskedMs: ev.t - send.tSend });
  }
  return { terminal, approvals };
}

/**
 * One scripted turn: the fake model answers the tagged user message with `calls`, then (after the
 * tool results come back) with `finalText`. Approval requests raised meanwhile are answered by
 * `onApproval`. `script` may replace the default two-step script: (rec, seq) => reply script.
 */
export async function toolTurn(g, conversationId, tag, calls, opts = {}) {
  const { model = BENCH_MODEL, onApproval = DENY, timeoutMs = 30_000, finalText = "done.", script = null, content = null, settleMs = 150 } = opts;
  g.gateway.state.captureText = true;
  g.gateway.on(tag, script ?? ((_r, seq) => (seq === 0 ? { chunks: ["calling. "], toolCalls: calls.map((c, i) => ({ id: `call_${tag}_${i}`, name: c.name, arguments: JSON.stringify(c.args) })) } : { chunks: [finalText] })));
  const send = await g.client.send(conversationId, content ?? `[[${tag}]] go`, { model });
  if (!send.started) return { started: false, send, approvals: [], results: [], asked: false };
  const runId = send.started.runId;
  const { terminal, approvals } = await waitForRunWithApprovals(g.client, conversationId, send, { onApproval, timeoutMs });
  await sleep(settleMs);
  const summary = summariseRun(g.client, runId);
  const upstream = g.gateway.byTag(tag);
  const toolMessages = upstream.flatMap((u) => u.toolMessages ?? []);
  const results = calls.map((_c, i) => {
    const m = toolMessages.find((x) => x.id === `call_${tag}_${i}`);
    if (!m) return { raw: null, json: null };
    let json = null;
    try {
      json = JSON.parse(m.content);
    } catch {
      json = null;
    }
    return { raw: m.content, json };
  });
  return { started: true, send, runId, assistantMessageId: send.started.assistantMessageId, approvals, asked: approvals.length > 0, results, summary, upstream, timedOut: !terminal, wallMs: terminal ? terminal.t - send.tSend : null };
}

/** Shorthand for a single `workspace_terminal_exec` call. */
export async function execProbe(g, conversationId, tag, command, opts = {}) {
  const r = await toolTurn(g, conversationId, tag, [{ name: "workspace_terminal_exec", args: { command } }], opts);
  const res = r.results?.[0] ?? { raw: null, json: null };
  const ran = res.json !== null && typeof res.json === "object" && "exitCode" in res.json;
  return { ...r, command, ran, exitCode: ran ? res.json.exitCode : null, stdout: ran ? String(res.json.stdout ?? "") : null, cwd: ran ? res.json.cwd : null, toolResult: (res.raw ?? "").slice(0, 300) };
}

/** Deterministic ASCII filler of roughly `tokens` estimated tokens, split into 4 KB chunks. */
export function fillerChunks(label, tokens) {
  const words = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet"];
  const parts = [`${label}-begin `];
  let len = parts[0].length;
  for (let i = 0; len < tokens * 4; i += 1) {
    const w = `${words[(i * 7) % words.length]}${i % 89} `;
    parts.push(w);
    len += w.length;
  }
  const text = `${parts.join("")}${label}-end.`;
  const chunks = [];
  for (let p = 0; p < text.length; p += 4096) chunks.push(text.slice(p, p + 4096));
  return chunks;
}

/** Sends a plain (no tool) tagged message and waits for the run to end. */
export async function plainTurn(g, conversationId, tag, text, reply, opts = {}) {
  return toolTurn(g, conversationId, tag, [], { ...opts, content: `[[${tag}]] ${text}`, script: typeof reply === "function" ? reply : () => (Array.isArray(reply) ? { chunks: reply, yieldEvery: 5 } : { chunks: [reply] }) });
}

export const palaceConfig = (id, name) => ({ palace: { id, name, backend: "embedded_sqlite", chunkSize: 800, chunkOverlap: 0, updatedAt: "" } });

export async function listMemories(g, palaceId) {
  const res = await g.client.commandRaw("list_memories", { palaceId, room: null, query: null, limit: 200 });
  return Array.isArray(res.json) ? res.json : [];
}

/**
 * Makes `model` compact once its context passes `thresholdTokens` (CTX-BENCH-01). It writes the
 * per-model reserve of the Settings page (`compaction.modelOverrides`, pi `modelOverrides`) through
 * `save_config`, so the product's own trigger decides; on the published 1,050,000-token window the
 * default reserve would put the threshold at 892,500 tokens, beyond what a bench turn can fill.
 */
export async function compactAbove(g, thresholdTokens, model = BENCH_MODEL) {
  const cfg = await g.client.command("get_config");
  const reserve = { kind: "tokens", value: PUBLISHED_GPT6_CONTEXT_WINDOW - thresholdTokens };
  const others = (cfg.compaction?.modelOverrides ?? []).filter((o) => o.modelId !== model);
  const compaction = { ...cfg.compaction, enabled: true, modelOverrides: [...others, { modelId: model, reserve }] };
  const saved = await g.client.commandRaw("save_config", { config: { ...cfg, apiKey: "", hasApiKey: true, compaction } });
  const read = (await g.client.command("get_config")).compaction?.modelOverrides?.find((o) => o.modelId === model);
  if (saved.status !== 200 || read?.reserve?.kind !== "tokens" || read.reserve.value !== reserve.value) {
    throw new Error(`could not set the compaction reserve for ${model}: HTTP ${saved.status} ${saved.text.slice(0, 200)}`);
  }
  return thresholdTokens;
}

/** The `compaction:start` / `compaction:end` events the server sent for one conversation. */
export function compactionEvents(g, conversationId) {
  return g.client.events
    .filter((e) => (e.event === "compaction:start" || e.event === "compaction:end") && e.payload?.conversationId === conversationId)
    .map((e) => ({ event: e.event, runId: e.payload.runId ?? null, reason: e.payload.reason, outcome: e.payload.outcome ?? null, willRetry: e.payload.willRetry ?? null, errorCode: e.payload.errorCode ?? null }));
}

/** Waits for a `compaction:end` of `conversationId` among the events after index `fromEvent`. */
export async function waitCompactionEnd(g, conversationId, fromEvent, timeoutMs = 20_000) {
  const events = g.client.events;
  return g.client.waitFor((e) => e.event === "compaction:end" && e.payload?.conversationId === conversationId && events.indexOf(e) >= fromEvent, timeoutMs);
}
