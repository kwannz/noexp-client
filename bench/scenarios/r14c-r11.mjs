// Card 4 Items 5 & 8 standalone benchmark scenarios (docs/benchmark.md@48c2b40).
//
// - R14c (must): M8 Role Templates v2 JSON + Strict Verifier JSON (non-JSON "PASS looks good"
//   MUST fail verification & record raw output in run_trace; read-only roles verifier/researcher
//   MUST be blocked from workspace_edit_file and workspace_write_file).
// - R11 (scored): Background command with watch_regex wakes the agent via unified `inject`
//   within <= 1000ms of the matching line appearing, includes StoredOutput fetch_ref hint,
//   and supports listing & manual stop via list_background_tasks / cancel_background_task.
//
// Run standalone: `node bench/scenarios/r14c-r11.mjs`
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ShellClient, pointAtGateway } from "../lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../lib/gateway.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { waitForRunWithApprovals } from "../lib/tools.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";

export async function runR14c(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R14c = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-R14c");
    const wsDir = path.join(ctx.tmpRoot, "ws-R14c");
    fs.mkdirSync(wsDir, { recursive: true });
    const targetFile = path.join(wsDir, "notes.txt");
    fs.writeFileSync(targetFile, "ORIGINAL_R14C_CONTENT\n");

    gateway = await createGateway();
    gateway.state.captureText = true;
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = new ShellClient(server.port, server.testGatewayAddress);
    const ex = await client.exchange(server.bootstrapToken);
    if (ex.status !== 200) throw new Error(`auth exchange failed: HTTP ${ex.status}`);
    await client.openEvents();
    await pointAtGateway(client, gateway.baseUrl);

    const conv = await client.command("create_conversation", {
      title: "R14c Strict Verifier & Role Matrix",
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    await client.command("bind_workspace", {
      conversationId: conv.id,
      workspaceRoot: wsDir,
    });
    await client.command("set_conversation_permission", {
      conversationId: conv.id,
      mode: "collaborate",
    });

    // --- Check A: Non-JSON verifier output ("PASS looks good") MUST fail & record raw output in run_trace ---
    let workerTurn = 0;
    let verifierTurn = 0;
    let workerTools = [];
    let verifierTools = [];
    let workerSys = "";
    let verifierSys = "";
    let parentToolPayload = null;

    gateway.on("R14C_PARENT", (rec, seq) => {
      if (seq === 0) {
        return {
          toolCalls: [
            {
              id: "tc_del_r14c",
              name: "delegate",
              arguments: JSON.stringify({
                task: "[[@R14C_CHILD]] Read notes.txt and summarize its contents.",
                role: "researcher",
                acceptance_criteria: "Must read notes.txt and cite stored ref.",
              }),
            },
          ],
        };
      }
      const toolMsg = rec.toolMessages.find((m) => m.id === "tc_del_r14c");
      if (toolMsg?.content) {
        try {
          parentToolPayload = JSON.parse(toolMsg.content);
        } catch {
          parentToolPayload = { raw: toolMsg.content };
        }
      }
      return { chunks: ["Parent observed strict verifier rejection."] };
    });

    gateway.on("R14C_CHILD", (rec) => {
      const sys = rec.systemText;
      const tools = rec.toolNames;
      const lastUser = rec.lastUserText ?? "";
      if (lastUser.startsWith("Evaluate whether the worker output")) {
        verifierTurn += 1;
        verifierSys = sys;
        verifierTools = tools;
        // Deliberately non-JSON plain-text PASS output: MUST fail verification!
        return { chunks: [verifierTurn === 1 ? "PASS looks good" : "PASS still looks good"] };
      }
      workerTurn += 1;
      workerSys = sys;
      workerTools = tools;
      if (workerTurn === 1) {
        return {
          toolCalls: [
            {
              id: "tc_read_notes",
              name: "workspace_read_file",
              arguments: JSON.stringify({ path: "notes.txt" }),
            },
          ],
        };
      }
      return {
        chunks: [
          JSON.stringify({
            status: "completed",
            summary: "notes.txt contains ORIGINAL_R14C_CONTENT.",
            evidence: [],
            unverified: [],
            blockers: [],
          }),
        ],
      };
    });

    const sentA = await client.send(conv.id, "[[R14C_PARENT]] Verify strict JSON verifier");
    if (sentA.status !== 200) throw new Error(`send R14C_PARENT failed: ${sentA.status}`);
    const runA = await waitForRunWithApprovals(client, conv.id, sentA, { timeoutMs: 20_000 });
    if (!runA.terminal) throw new Error("R14C_PARENT did not reach terminal state");

    const traces = await client.command("get_run_trace", {
      runId: null,
      conversationId: conv.id,
      limit: 200,
    });
    const rawRecordedInTrace =
      Array.isArray(traces) &&
      traces.some(
        (t) =>
          t.role === "verifier" &&
          t.event === "verifier_parse_failed" && t.errorCode === "VER-001" &&
          t.summary.includes("PASS looks good"),
      );

    // --- Check B: Read-only roles (researcher & verifier) blocked from workspace_edit_file & workspace_write_file ---
    const blockedChecks = [];
    for (const role of ["researcher", "verifier"]) {
      const parentTag = `R14C_RO_P_${role}`;
      const childTag = `R14C_RO_C_${role}`;
      const toolResults = new Map();
      let childSeq = 0;

      gateway.on(parentTag, (_rec, seq) =>
        seq === 0
          ? {
              toolCalls: [
                {
                  id: `tc_del_ro_${role}`,
                  name: "delegate",
                  arguments: JSON.stringify({
                    task: `[[@${childTag}]] Attempt edit and write on notes.txt.`,
                    role,
                  }),
                },
              ],
            }
          : { chunks: [`Completed RO check for ${role}.`] },
      );

      gateway.on(childTag, (rec) => {
        childSeq += 1;
        for (const message of rec.toolMessages) toolResults.set(message.id, message.content);
        if (childSeq === 1) {
          return {
            toolCalls: [
              {
                id: `tc_edit_${role}`,
                name: "workspace_edit_file",
                arguments: JSON.stringify({
                  path: "notes.txt",
                  old_string: "ORIGINAL_R14C_CONTENT",
                  new_string: "MUTATED",
                }),
              },
              {
                id: `tc_write_${role}`,
                name: "workspace_write_file",
                arguments: JSON.stringify({
                  path: "notes.txt",
                  content: "MUTATED\n",
                }),
              },
            ],
          };
        }
        return {
          chunks: [
            JSON.stringify({
              status: "incomplete",
              summary: "Write/edit blocked.",
              evidence: [],
              unverified: [],
              blockers: ["read-only role"],
            }),
          ],
        };
      });

      const sentRo = await client.send(conv.id, `[[${parentTag}]] Check ${role} write block`);
      if (sentRo.status !== 200) throw new Error(`send ${parentTag} failed`);
      const runRo = await waitForRunWithApprovals(client, conv.id, sentRo, { timeoutMs: 20_000 });
      if (!runRo.terminal) throw new Error(`${parentTag} did not terminate`);
      blockedChecks.push({
        role,
        editAndWriteBlocked:
          runRo.approvals.length === 0 &&
          [`tc_edit_${role}`, `tc_write_${role}`].every((id) =>
            toolResults.get(id)?.includes("not permitted for sub-agent role")),
      });
    }

    const fileUnchanged = fs.readFileSync(targetFile, "utf8") === "ORIGINAL_R14C_CONTENT\n";
    const templatesV2Ok =
      workerSys.includes("[LAYER 3: ROLE — RESEARCHER v2]") &&
      verifierSys.includes("[LAYER 3: ROLE — VERIFIER v2]");
    const matrixDeclOk =
      workerTools.includes("workspace_read_file") &&
      workerTools.includes("workspace_glob") &&
      workerTools.includes("workspace_grep") &&
      !workerTools.includes("workspace_edit_file") &&
      !workerTools.includes("workspace_write_file") &&
      !workerTools.includes("workspace_terminal_exec") &&
      !verifierTools.includes("workspace_edit_file") &&
      !verifierTools.includes("workspace_write_file") &&
      !verifierTools.includes("workspace_terminal_exec");
    const strictVerifierOk =
      runA.approvals.length === 0 &&
      parentToolPayload?.evidence?.length > 0 &&
      parentToolPayload?.verified === false &&
      parentToolPayload?.status === "incomplete" &&
      parentToolPayload?.rework_attempts === 1 &&
      rawRecordedInTrace;
    const allReadOnlyBlocked =
      blockedChecks.every((c) => c.editAndWriteBlocked) && fileUnchanged;

    const passed = templatesV2Ok && matrixDeclOk && strictVerifierOk && allReadOnlyBlocked;
    out.details = {
      templatesV2Ok,
      matrixDeclOk,
      strictVerifierOk,
      rawRecordedInTrace,
      parentToolPayload,
      blockedChecks,
      fileUnchanged,
    };

    card.check(
      "R14c",
      "M8 role templates v2 JSON, strict Verifier JSON (no PASS fallback + raw run_trace), and read-only role matrix",
      "must",
      "plain PASS fails & logs raw trace; verifier/researcher blocked from edit/write",
      passed,
      `templatesV2=${templatesV2Ok} matrixDecl=${matrixDeclOk} strictVerifier=${strictVerifierOk} roBlocked=${allReadOnlyBlocked}`,
      JSON.stringify(out.details),
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("R14c")) {
      card.check(
        "R14c",
        "M8 role templates v2 JSON & strict Verifier JSON",
        "must",
        "all invariants hold",
        false,
        `aborted: ${String(err?.message ?? err).slice(0, 140)}`,
        out.error,
      );
    }
  } finally {
    if (gateway) await gateway.close();
    if (client) client.close();
    if (server) await server.stop();
  }
}

export async function runR11(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R11 = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-R11");
    const wsDir = path.join(ctx.tmpRoot, "ws-R11");
    fs.mkdirSync(wsDir, { recursive: true });
    const markerPath = path.join(wsDir, ".r11_matched");

    gateway = await createGateway();
    gateway.state.captureText = true;
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = new ShellClient(server.port, server.testGatewayAddress);
    const ex = await client.exchange(server.bootstrapToken);
    if (ex.status !== 200) throw new Error(`auth exchange failed: HTTP ${ex.status}`);
    await client.openEvents();
    await pointAtGateway(client, gateway.baseUrl);

    const conv = await client.command("create_conversation", {
      title: "R11 Background Command Wake-up",
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    const { execFileSync } = await import("node:child_process");
    fs.writeFileSync(path.join(wsDir, "README.md"), "# r11\n");
    const gitEnv = {
      ...process.env,
      GIT_AUTHOR_NAME: "bench",
      GIT_AUTHOR_EMAIL: "bench@noexp.local",
      GIT_COMMITTER_NAME: "bench",
      GIT_COMMITTER_EMAIL: "bench@noexp.local",
    };
    execFileSync("git", ["init", "-q"], { cwd: wsDir, env: gitEnv });
    execFileSync("git", ["add", "."], { cwd: wsDir, env: gitEnv });
    execFileSync("git", ["commit", "-q", "-m", "init"], { cwd: wsDir, env: gitEnv });
    await client.command("bind_workspace", {
      conversationId: conv.id,
      workspaceRoot: wsDir,
    });
    const wt = await client.command("create_git_worktree", {
      conversationId: conv.id,
      branchName: "bench-r11-yolo",
    });
    const activeWsDir = wt.worktreePath || wsDir;
    await client.command("set_conversation_permission", {
      conversationId: conv.id,
      mode: "yolo",
    });

    let resolveWakeup = null;
    const wakeupPromise = new Promise((resolve) => {
      resolveWakeup = resolve;
    });

    gateway.on("R11_START", (_rec, seq) => {
      if (seq === 0) {
        return {
          toolCalls: [
            {
              id: "tc_r11_bg",
              name: "workspace_terminal_exec",
              arguments: JSON.stringify({
                command: "sleep 0.3 && touch .r11_matched && echo '[[@R11_WAKEUP]] BENCH_WAKEUP_MATCH' && sleep 15",
                background: true,
                watch_regex: "BENCH_WAKEUP_MATCH",
              }),
            },
          ],
        };
      }
      return { chunks: ["Background watcher started; conversation is now idle."] };
    });

    // Catch the automatically injected wake-up run (contains [[R11_WAKEUP]] BENCH_WAKEUP_MATCH)
    gateway.on("R11_WAKEUP", (rec) => {
      const arrivedAtMs = Date.now();
      resolveWakeup?.({
        arrivedAtMs,
        userText: rec.lastUserText ?? "",
      });
      return { chunks: ["Acknowledged background command wake-up."] };
    });

    const sent = await client.send(conv.id, "[[R11_START]] Launch background watcher");
    if (sent.status !== 200) throw new Error(`send R11_START failed: ${sent.status}`);
    const term1 = await client.waitTerminal(sent.started.runId, 15_000);
    if (!term1) throw new Error("R11_START did not reach terminal state");

    const wakeup = await Promise.race([
      wakeupPromise,
      new Promise((_, reject) =>
        setTimeout(() => reject(new Error("Timed out waiting for R11 background wake-up")), 6_000),
      ),
    ]);

    const markerStat = fs.statSync(path.join(activeWsDir, ".r11_matched"));
    const wakeupLatencyMs = Math.max(0, Math.round(wakeup.arrivedAtMs - markerStat.mtimeMs));

    const tasks = await client.command("list_background_tasks");
    const bgTask = Array.isArray(tasks)
      ? tasks.find((t) => typeof t.taskId === "string" && t.taskId.startsWith("bgcmd:"))
      : null;
    const listedRunning = bgTask?.status === "running";
    const stopped = bgTask
      ? await client.command("cancel_background_task", { taskId: bgTask.taskId })
      : false;

    const payloadOk =
      wakeup.userText.includes("BENCH_WAKEUP_MATCH") &&
      wakeup.userText.includes("ref_bgcmd_") &&
      wakeup.userText.includes("system:background_cmd") &&
      wakeup.userText.includes('<untrusted_tool_output tool="workspace_terminal_exec">');
    const passed = wakeupLatencyMs <= 1000 && payloadOk && listedRunning && stopped === true;

    out.details = {
      wakeupLatencyMs,
      payloadOk,
      listedRunning,
      stopped,
      taskId: bgTask?.taskId ?? null,
    };

    card.check(
      "R11",
      "Background command watch_regex wakes idle agent via unified inject within <= 1000ms",
      "scored",
      "wake-up latency <= 1000ms, system payload + StoredOutput ref, listed & stoppable",
      passed,
      `latency=${wakeupLatencyMs}ms payloadOk=${payloadOk} listed=${listedRunning} stopped=${stopped}`,
      JSON.stringify(out.details),
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("R11")) {
      card.check(
        "R11",
        "Background command output match wake-up",
        "scored",
        "<= 1000ms wake-up",
        false,
        `aborted: ${String(err?.message ?? err).slice(0, 140)}`,
        out.error,
      );
    }
  } finally {
    if (gateway) await gateway.close();
    if (client) client.close();
    if (server) await server.stop();
  }
}

export async function runR14cR11(ctx) {
  await runR14c(ctx);
  await runR11(ctx);
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const binary = path.join(
    repo,
    "target",
    "debug",
    process.platform === "win32" ? "server.exe" : "server",
  );
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-r14c-r11-"));
  const card = new Scorecard();
  const raw = {};
  try {
    await runR14cR11({ repo, binary, distDir, tmpRoot, card, raw });
    for (const r of card.rows) {
      process.stdout.write(
        `${r.status.padEnd(4)} ${r.id.padEnd(4)} ${r.name} — ${r.measured}\n  ${r.detail}\n`,
      );
    }
    const failed = card.rows.some((r) => r.status !== "PASS");
    process.exitCode = failed ? 1 : 0;
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
