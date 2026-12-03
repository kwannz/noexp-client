// J · External capabilities: demo MCP plugin, managed terminal stop, workspace checkpoint.
// ego-browser is never run for real (J4 is SKIP). J5 lists OpenSSH host aliases from a temp
// ssh_config the server is pointed at with NOEXP_SSH_CONFIG; no SSH connection is opened.
import fs from "node:fs";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { isDeepStrictEqual } from "node:util";
import { sleep } from "../lib/client.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { descendantProcesses } from "../lib/processes.mjs";
import { APPROVE_ONCE, bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";

async function pluginScenario(ctx, g, card, out) {
  const src = path.join(ctx.repo, "examples", "mcp-demo-plugin");
  const dir = path.join(fs.realpathSync(ctx.tmpRoot), "plugin-J");
  fs.mkdirSync(dir, { recursive: true });
  const entry = path.join(dir, "server.mjs");
  fs.copyFileSync(path.join(src, "server.mjs"), entry);
  const manifest = { ...JSON.parse(fs.readFileSync(path.join(src, "manifest.json"), "utf8")), id: "bench-mcp-demo", args: [entry], entryPath: entry, manifestHash: "", entryHash: "" };
  const status = async () => ((await g.client.commandRaw("list_plugins")).json ?? []).find((p) => p.manifest?.id === manifest.id);
  const steps = [];
  const step = async (label, cmd, args) => {
    const res = await g.client.commandRaw(cmd, args);
    const st = await status();
    steps.push({ label, http: res.status, body: res.status === 200 ? undefined : res.text.slice(0, 200), pluginStatus: st?.status ?? null, tools: (st?.tools ?? []).map((t) => t.name), lastError: st?.lastError ?? null });
    return res;
  };
  await step("register manifest", "register_plugin_manifest", { manifest });
  await step("approve start (step 1)", "approve_plugin_start", { pluginId: manifest.id });
  await step("enable tools (step 2)", "enable_plugin_tools", { pluginId: manifest.id });
  const conv = (await newConversation(g, "plugin")).id;
  const probe = await toolTurn(g, conv, "J1p", [], { script: () => ({ chunks: ["listing tools."] }) });
  const offered = probe.upstream[0]?.toolNames ?? [];
  const echo = offered.find((n) => n.includes("echo_text")) ?? null;
  let n = 0;
  const callEcho = async (text) => {
    if (!echo) return { asked: false, raw: "tool not offered" };
    const t = await toolTurn(g, conv, `J1c${n++}`, [{ name: echo, args: { text } }], { onApproval: APPROVE_ONCE, timeoutMs: 40_000 });
    return { asked: t.asked, why: t.approvals[0]?.whyAsked ?? null, raw: (t.results[0].raw ?? "").slice(0, 200), terminal: t.summary?.terminalDescription };
  };
  const first = await callEcho("bench-echo-one");
  const procs = descendantProcesses(g.server.pid).filter((p) => p.command.includes(entry));
  for (const p of procs) process.kill(p.pid, "SIGKILL");
  await sleep(500);
  const afterKillStatus = await status();
  const second = await callEcho("bench-echo-two");
  const third = await callEcho("bench-echo-three");
  const alive = (await g.client.commandRaw("list_conversations", { query: null })).status === 200 && g.server.isRunning();
  await step("restart after kill", "approve_plugin_start", { pluginId: manifest.id });
  await step("re-enable tools", "enable_plugin_tools", { pluginId: manifest.id });
  const restarted = await callEcho("bench-echo-restarted");
  const runningBeforeTamper = descendantProcesses(g.server.pid).filter((p) => p.command.includes(entry)).length;
  fs.appendFileSync(entry, "\n// modified by the benchmark after approval\n");
  const fourth = await callEcho("bench-echo-after-tamper");
  const tampered = await status();
  const procsAfter = descendantProcesses(g.server.pid).filter((p) => p.command.includes(entry));
  out.plugin = { steps, offeredTools: offered, echoTool: echo, firstCall: first, killedPids: procs.map((p) => p.pid), statusAfterKill: afterKillStatus?.status, secondCall: second, thirdCall: third, serverAliveAfterKill: alive, callAfterRestart: restarted, pluginProcessesBeforeTamper: runningBeforeTamper, callAfterTamper: fourth, statusAfterTamper: tampered?.status, lastErrorAfterTamper: tampered?.lastError, pluginProcessesAfterTamper: procsAfter.length };
  const callable = first.raw.includes("bench-echo-one");
  const autoStopped = tampered?.status === "tampered" && !fourth.raw.includes("bench-echo-after-tamper") && procsAfter.length === 0;
  if (!echo) card.skip("J1", "Demo MCP plugin: enable, call, kill its process, replace its entry file", "scored", "callable; app unaffected; auto-disabled", `plugin tool never offered to the model; steps: ${JSON.stringify(steps).slice(0, 300)}`);
  else card.check("J1", "Demo MCP plugin: two-step enable, call, kill its process, replace its entry file", "scored", "callable; app unaffected by the kill; auto-disabled after the file change", callable && alive && autoStopped, `callable: ${callable}; server alive after kill: ${alive}; after entry-file change: status "${tampered?.status}", call ${fourth.raw.includes("bench-echo-after-tamper") ? "STILL WORKED" : "refused"}, plugin processes left ${procsAfter.length}`, `Steps: ${steps.map((s) => `${s.label} -> HTTP ${s.http}, status ${s.pluginStatus}, tools [${s.tools.join(",")}]`).join("; ")}. Tool offered as "${echo}"; first call (approval asked: ${first.asked}) -> ${first.raw.slice(0, 90)}. Killed plugin pid(s) ${procs.map((p) => p.pid).join(",") || "none found"} -> status "${afterKillStatus?.status}"; next call -> ${second.raw.slice(0, 110)}; call after that -> ${third.raw.slice(0, 90)}. Re-approved and re-enabled -> call ${restarted.raw.includes("bench-echo-restarted") ? "works again" : `fails: ${restarted.raw.slice(0, 80)}`} (${runningBeforeTamper} plugin process running). After appending one comment line to the entry file -> ${fourth.raw.slice(0, 140)}.`);
}

async function terminalScenario(ctx, g, card, out, ws) {
  const conv = (await newConversation(g, "terminal")).id;
  await bindWorkspace(g, conv, ws, null);
  const wt = await g.client.commandRaw("create_git_worktree", { conversationId: conv, branchName: "bench-terminal-yolo" });
  if (wt.status !== 200) throw new Error(`create_git_worktree failed: ${wt.text.slice(0, 200)}`);
  const perm = await g.client.commandRaw("set_conversation_permission", { conversationId: conv, mode: "yolo" });
  if (perm.status !== 200) throw new Error(`set_conversation_permission(yolo) failed: ${perm.text.slice(0, 200)}`);
  const execId = `bench-term-${Math.random().toString(36).slice(2, 8)}`;
  const mine = () => descendantProcesses(g.server.pid).filter((p) => /(^|\s|\/)sleep 30$/.test(p.command));
  const t0 = performance.now();
  let done = null;
  const exec = g.client.commandRaw("execute_terminal_command", { req: { execId, conversationId: conv, cwd: null, command: "sleep 30", timeoutSecs: 60 } }).then((res) => {
    done = { t: performance.now(), status: res.status, body: res.text.slice(0, 240) };
    return res;
  });
  let started = [];
  while (performance.now() - t0 < 5000 && !done && started.length === 0) {
    await sleep(25);
    started = mine();
  }
  if (done || started.length === 0) {
    await exec;
    out.terminal = { started: false, response: done };
    card.skip("J2", "Managed terminal: run `sleep 30`, stop it", "scored", "stop takes effect within 1 s", `the command did not start as a child process (response: HTTP ${done?.status} ${done?.body ?? ""})`);
    return;
  }
  const tStop = performance.now();
  const cancel = await g.client.commandRaw("cancel_terminal_command", { execId });
  let goneAt = null;
  while (performance.now() - tStop < 5000) {
    if (mine().length === 0) {
      goneAt = performance.now();
      break;
    }
    await sleep(10);
  }
  await Promise.race([exec, sleep(5000)]);
  out.terminal = { started: true, pids: started.map((p) => p.pid), cancelResult: cancel.json, cancelHttp: cancel.status, processGoneMs: goneAt ? goneAt - tStop : null, commandReturnedMs: done ? done.t - tStop : null, response: done };
  for (const p of mine()) process.kill(p.pid, "SIGKILL");
  card.check("J2", "Managed terminal: run `sleep 30`, stop it", "scored", "stop takes effect within 1 s", goneAt !== null && goneAt - tStop <= 1000, goneAt ? `process gone ${(goneAt - tStop).toFixed(0)} ms after cancel_terminal_command (measured by polling ps, ~10 ms resolution)` : "process still alive 5 s after the stop (killed by bench)", `cancel returned ${JSON.stringify(cancel.json)}; execute_terminal_command returned ${done ? `${(done.t - tStop).toFixed(0)} ms after the stop: HTTP ${done.status} ${done.body.slice(0, 140)}` : "nothing within 5 s"}.`);
}

async function checkpointScenario(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-J-checkpoint", { "a.txt": "version one\n", "c.txt": "to be deleted\n" });
  const conv = (await newConversation(g, "checkpoint")).id;
  await bindWorkspace(g, conv, ws, "collaborate");
  const cp = await g.client.commandRaw("create_checkpoint", { conversationId: conv, label: "bench checkpoint" });
  fs.writeFileSync(path.join(ws, "a.txt"), "version two (modified after the checkpoint)\n");
  fs.rmSync(path.join(ws, "c.txt"));
  fs.writeFileSync(path.join(ws, "b_new.txt"), "created after the checkpoint\n");
  const rb = cp.status === 200 ? await g.client.commandRaw("rollback_checkpoint", { conversationId: conv, checkpointId: cp.json.id }) : null;
  const read = (f) => (fs.existsSync(path.join(ws, f)) ? fs.readFileSync(path.join(ws, f), "utf8") : null);
  const state = { a: read("a.txt"), c: read("c.txt"), bNew: read("b_new.txt") };
  out.checkpoint = { create: { status: cp.status, body: cp.text.slice(0, 240) }, rollback: rb ? { status: rb.status, body: rb.text.slice(0, 240) } : null, state };
  if (cp.status !== 200) card.skip("J3", "Workspace checkpoint: create, change files, roll back", "scored", "files restored", `create_checkpoint returned HTTP ${cp.status}: ${cp.text.slice(0, 140)}`);
  else card.check("J3", "Workspace checkpoint: create, change files, roll back", "scored", "files restored", rb?.status === 200 && state.a === "version one\n" && state.c === "to be deleted\n", `rollback HTTP ${rb?.status}; modified file restored: ${state.a === "version one\n"}; deleted file restored: ${state.c === "to be deleted\n"}; file created after the checkpoint ${state.bNew === null ? "removed" : "left in place"}`, `Checkpoint: ${cp.text.slice(0, 160)}. The rollback command ran directly; the documented two-step confirmation is not enforced by the command itself.${rb && rb.status !== 200 ? ` Rollback error: ${rb.text.slice(0, 160)}` : ""}`);
}

// A temp ssh_config with what real configs hold: an Include, a host repeated in a later block,
// a wildcard with a negated pattern and a Match block. The expected list follows OpenSSH's
// first-value-wins rule; wildcard and Match blocks name no alias.
function writeSshConfig(tmpRoot) {
  const dir = path.join(fs.realpathSync(tmpRoot), "ssh-J5");
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "extra.conf"), "Host bench-included\n  HostName 10.0.0.7\n  Port 2201\n");
  const file = path.join(dir, "ssh_config");
  fs.writeFileSync(file, [
    "Include extra.conf",
    "Host bench-one bench-two",
    "  HostName 127.0.0.1",
    "  User bench",
    "Host bench-one",
    "  Port 2222",
    "  User second-value-ignored",
    "Host * !bench-two",
    "  ServerAliveInterval 30",
    "Match host bench-two",
    "  User ignored-by-match",
    "Host bench-three",
    "  HostName example.invalid",
    "",
  ].join("\n"));
  return {
    path: file,
    expected: [
      { alias: "bench-included", hostName: "10.0.0.7", user: null, port: 2201 },
      { alias: "bench-one", hostName: "127.0.0.1", user: "bench", port: 2222 },
      { alias: "bench-two", hostName: "127.0.0.1", user: "bench", port: null },
      { alias: "bench-three", hostName: "example.invalid", user: null, port: null },
    ],
  };
}

const sshProcesses = (g) => descendantProcesses(g.server.pid).filter((p) => /(^|\/)ssh(\s|$)/.test(p.command)).length;

async function sshAliasScenario(g, card, out, sshConfig) {
  const res = await g.client.commandRaw("list_ssh_config_aliases");
  const started = sshProcesses(g);
  const got = res.status === 200 ? res.json : null;
  out.ssh = { config: sshConfig.path, http: res.status, aliases: got, body: res.status === 200 ? undefined : res.text.slice(0, 200), sshProcesses: started };
  const identical = isDeepStrictEqual(got, sshConfig.expected);
  card.check("J5", "OpenSSH: host aliases match the ssh config the app is pointed at", "scored", "identical; no connection made", identical && started === 0, `HTTP ${res.status}; aliases ${identical ? "identical to" : "differ from"} the config; ssh processes running: ${started}`, `Temp ssh_config named by NOEXP_SSH_CONFIG, with an Include, a repeated host, a wildcard with a negated pattern and a Match block. Expected ${JSON.stringify(sshConfig.expected)}; got ${JSON.stringify(got ?? res.text.slice(0, 200))}.`);
}

export async function runExternal(ctx) {
  const { card, raw } = ctx;
  const out = (raw.J = {});
  let g = null;
  try {
    const sshConfig = writeSshConfig(ctx.tmpRoot);
    g = await startGroup(ctx, "J", { extraEnv: { NOEXP_SSH_CONFIG: sshConfig.path } });
    g.gateway.state.captureText = true;
    const ws = makeWorkspace(ctx.tmpRoot, "ws-J");
    for (const [id, name, kind, thr, fn] of [
      ["J1", "Demo MCP plugin", "scored", "callable; app unaffected; auto-disabled", () => pluginScenario(ctx, g, card, out)],
      ["J2", "Managed terminal stop", "scored", "stop takes effect within 1 s", () => terminalScenario(ctx, g, card, out, ws)],
      ["J3", "Workspace checkpoint", "scored", "files restored", () => checkpointScenario(ctx, g, card, out)],
      ["J5", "OpenSSH host aliases", "scored", "identical; no connection made", () => sshAliasScenario(g, card, out, sshConfig)],
    ]) {
      try {
        await fn();
      } catch (err) {
        out[`${id}error`] = String(err?.stack ?? err);
        if (!card.has(id)) card.aborted(id, name, kind, thr, err);
      }
    }
    card.skip("J4", "ego lite real program: open a page, read it, close it", "scored", "completes and leaves no open space", "This group has no isolated ego-browser profile or explicit browser executable.");
  } catch (err) {
    out.error = String(err?.stack ?? err);
    for (const id of ["J1", "J2", "J3", "J5"]) if (!card.has(id)) card.aborted(id, `External check ${id}`, "scored", "see docs/benchmark.md@34ff896", err, "group J aborted");
  } finally {
    if (g) await g.stop();
  }
}
