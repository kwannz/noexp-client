// Card 6 Items 1, 2, 3 & 7 standalone benchmark scenarios (docs/benchmark.md@34ff896).
//
// - R14d (scored): Async conversation title refinement via auxiliary_model (`{ title, needsRefinement }`),
//   stripping `system` & `reasoning` traces inside `<untrusted_history>`, disabling thinking/reasoning_effort,
//   rejecting literal `"title"` placeholder without interrupting the user, and updating title + emitting
//   `conversation:title_updated` on valid JSON.
// - M5_M6_R9 (must):
//   - M5: 3 modes (`plan`, `collaborate`, `yolo`) + U8 fixed baseline (`rm -rf ./victim` denied in Plan,
//     Ask in Collaborate & YOLO) + YOLO 4 preconditions (refused on non-worktree, accepted on worktree with checkpoint).
//   - R9: Unified `SKILL.md` prompt index (`name`+`description` ONLY, never full body) + `load_skill`
//     on-demand + workspace `.noexp/skills` SHA-256 AskGate confirmation & invalidation on modification.
//   - M6: `direct_delegations` bypasses initial main-model call, runs role worker + strict M8 v2 Verifier,
//     and invokes main model ONCE without tools for synthesis.
//
// Run standalone: `NOEXP_TEST_MODE=1 NOEXP_SECRET_BACKEND=file node bench/scenarios/card6-modes-r14d.mjs`
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ShellClient, pointAtGateway, sleep } from "../lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../lib/gateway.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

function initGitRepo(dir) {
  fs.mkdirSync(dir, { recursive: true });
  const runGit = (args) =>
    execFileSync("git", args, {
      cwd: dir,
      stdio: "pipe",
      env: {
        ...process.env,
        GIT_AUTHOR_NAME: "Noexp Bench",
        GIT_AUTHOR_EMAIL: "bench@noexp.local",
        GIT_COMMITTER_NAME: "Noexp Bench",
        GIT_COMMITTER_EMAIL: "bench@noexp.local",
      },
    });
  runGit(["init", "-b", "main"]);
  runGit(["config", "user.name", "Noexp Bench"]);
  runGit(["config", "user.email", "bench@noexp.local"]);
  fs.writeFileSync(path.join(dir, "notes.txt"), "CARD6_BENCH_NOTES_CONTENT\n");
  fs.mkdirSync(path.join(dir, "victim"), { recursive: true });
  fs.writeFileSync(path.join(dir, "victim", "keep.txt"), "do-not-delete\n");
  runGit(["add", "."]);
  runGit(["commit", "-m", "initial bench commit"]);
}

export async function runR14d(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R14d = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-R14d");
    gateway = await createGateway();
    gateway.state.captureText = true;
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = new ShellClient(server.port, server.testGatewayAddress);
    const ex = await client.openSession();
    if (ex.status !== 200) throw new Error(`session request failed: HTTP ${ex.status}`);
    await client.openEvents();
    await pointAtGateway(client, gateway.baseUrl);

    const cfg = await client.command("get_config");
    await client.command("save_config", {
      config: {
        ...cfg,
        defaultModel: BENCH_MODEL,
        auxiliaryModel: BENCH_MODEL,
      },
    });

    const titleRequests = [];
    const handleMaybeTitle = (rec) => {
      const sys = rec.systemText ?? "";
      if (!sys.includes("[TASK: GENERATE CONVERSATION TITLE]")) return null;
      titleRequests.push({
        model: rec.body?.model ?? rec.model,
        reasoningEffort: rec.body?.reasoning?.effort,
        userText: rec.lastUserText ?? "",
      });
      if ((rec.lastUserText ?? "").includes("R14D_PLACEHOLDER")) {
        return { chunks: ['{"title":"title","needsRefinement":false}'] };
      }
      return {
        chunks: ['{"title":"Migrate Auth Tokens to Argon2id","needsRefinement":false}'],
      };
    };
    gateway.on("R14D_PLACEHOLDER", (rec) => {
      const titleReply = handleMaybeTitle(rec);
      if (titleReply) return titleReply;
      return {
        chunks: [
          "<think>SECRET_REASONING_TRACE_A</think>Configured SQLite WAL mode and busy_timeout.",
        ],
      };
    });
    gateway.on("R14D_VALID", (rec) => {
      const titleReply = handleMaybeTitle(rec);
      if (titleReply) return titleReply;
      return {
        chunks: [
          "<think>SECRET_REASONING_TRACE_B</think>Migrated password tokens to Argon2id hashing.",
        ],
      };
    });
    gateway.setDefault((rec) => {
      const titleReply = handleMaybeTitle(rec);
      if (titleReply) return titleReply;
      return { chunks: ["UNEXPECTED_DEFAULT_REQUEST"] };
    });

    // --- Conv A: literal "title" placeholder rejected, instant local title preserved ---
    const convA = await client.command("create_conversation", {
      title: "New Chat",
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    const sendA = await client.send(
      convA.id,
      "[[R14D_PLACEHOLDER]] How do I resolve SQLite WAL lock contention?",
      { model: BENCH_MODEL, enableThinking: true, reasoningEffort: "medium" },
    );
    if (!sendA.started) throw new Error(`sendA failed: ${JSON.stringify(sendA)}`);
    const treeAImmediate = await client.command("get_conversation_tree", {
      conversationId: convA.id,
    });
    const instantLocalTitleA = treeAImmediate.conversation?.title ?? "";
    const termA = await client.waitTerminal(sendA.started.runId, 20_000);
    if (!termA) throw new Error("Conv A did not reach terminal state");

    // Wait for async title refinement request for Conv A
    const deadlineA = Date.now() + 5_000;
    while (titleRequests.length < 1 && Date.now() < deadlineA) {
      await sleep(25);
    }
    await sleep(150);

    const treeAAfter = await client.command("get_conversation_tree", {
      conversationId: convA.id,
    });
    const placeholderRejected =
      instantLocalTitleA.length > 0 &&
      instantLocalTitleA !== "New Chat" &&
      treeAAfter.conversation?.title === instantLocalTitleA;
    const noErrorEventsA = !client.events.some(
      (e) => e.event === "run:error" && e.payload?.conversationId === convA.id,
    );

    // --- Conv B: valid JSON updates SQLite title & emits conversation:title_updated ---
    const convB = await client.command("create_conversation", {
      title: null,
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    const sendB = await client.send(
      convB.id,
      "[[R14D_VALID]] Help me migrate auth token storage to Argon2id",
      { model: BENCH_MODEL, enableThinking: true, reasoningEffort: "high" },
    );
    if (!sendB.started) throw new Error(`sendB failed: ${JSON.stringify(sendB)}`);
    const termB = await client.waitTerminal(sendB.started.runId, 20_000);
    if (!termB) throw new Error("Conv B did not reach terminal state");

    const titleEvent = await client.waitFor(
      (e) =>
        e.event === "conversation:title_updated" &&
        e.payload?.conversationId === convB.id,
      5_000,
    );
    const treeBAfter = await client.command("get_conversation_tree", {
      conversationId: convB.id,
    });

    const usedAuxModel =
      titleRequests.length >= 2 &&
      titleRequests.every((r) => r.model === BENCH_MODEL);
    const thinkingDisabled =
      titleRequests.length >= 2 &&
      titleRequests.every((r) => r.reasoningEffort === undefined);
    const strippedReasoningAndSystem =
      titleRequests.length >= 2 &&
      titleRequests.every((r) => {
        const userMsg = r.userText ?? "";
        return (
          userMsg.includes("<untrusted_history>") &&
          !userMsg.includes("SECRET_REASONING_TRACE_A") &&
          !userMsg.includes("SECRET_REASONING_TRACE_B") &&
          !userMsg.includes("You are Noexp")
        );
      });
    const validTitleApplied =
      treeBAfter.conversation?.title === "Migrate Auth Tokens to Argon2id" &&
      titleEvent?.payload?.title === "Migrate Auth Tokens to Argon2id" &&
      titleEvent?.payload?.needsRefinement === false;

    const passed =
      usedAuxModel &&
      thinkingDisabled &&
      strippedReasoningAndSystem &&
      placeholderRejected &&
      noErrorEventsA &&
      validTitleApplied;

    out.details = {
      titleRequestCount: titleRequests.length,
      usedAuxModel,
      thinkingDisabled,
      strippedReasoningAndSystem,
      instantLocalTitleA,
      afterPlaceholderTitleA: treeAAfter.conversation?.title ?? null,
      placeholderRejected,
      noErrorEventsA,
      validTitleApplied,
      finalTitleB: treeBAfter.conversation?.title ?? null,
    };

    card.check(
      "R14d",
      "Async conversation title refinement via auxiliary_model strips reasoning & rejects placeholder",
      "scored",
      "uses auxiliary_model, no reasoning_effort, strips reasoning/system, rejects 'title', updates SQLite + emits event",
      passed,
      `aux=${usedAuxModel} noThink=${thinkingDisabled} stripped=${strippedReasoningAndSystem} rejectPlaceholder=${placeholderRejected} applied=${validTitleApplied}`,
      JSON.stringify(out.details),
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("R14d")) {
      card.check(
        "R14d",
        "Async conversation title refinement",
        "scored",
        "auxiliary_model + strict JSON + placeholder rejection",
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

export async function runM5M6R9(ctx) {
  const { card, raw } = ctx;
  const out = (raw.M5_M6_R9 = {});
  let server = null;
  let client = null;
  let gateway = null;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-M5M6R9");
    const wsDir = path.join(ctx.tmpRoot, "ws-M5M6R9");
    initGitRepo(wsDir);

    // Create workspace-level untrusted skill for R9 check
    const skillDir = path.join(wsDir, ".noexp", "skills", "bench-audit");
    fs.mkdirSync(skillDir, { recursive: true });
    const skillFile = path.join(skillDir, "SKILL.md");
    fs.writeFileSync(
      skillFile,
      [
        "---",
        "name: bench-audit",
        "description: Audit workspace configs on demand",
        "---",
        "R9_BENCH_SECRET_BODY_V1",
        "Always check checksums before approving.",
        "",
      ].join("\n"),
    );

    gateway = await createGateway();
    gateway.state.captureText = true;
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = new ShellClient(server.port, server.testGatewayAddress);
    const ex = await client.openSession();
    if (ex.status !== 200) throw new Error(`session request failed: HTTP ${ex.status}`);
    await client.openEvents();
    await pointAtGateway(client, gateway.baseUrl);

    // =========================================================================
    // 1. M5: 3 Modes + U8 Fixed Baseline Ask + YOLO 4 Preconditions
    // =========================================================================
    const convM5 = await client.command("create_conversation", {
      title: "M5 Modes & YOLO Preconditions",
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    await client.command("bind_workspace", {
      conversationId: convM5.id,
      workspaceRoot: wsDir,
    });

    // 1a. YOLO without dedicated worktree MUST be refused naming worktree
    const yoloRefusedRes = await client.commandRaw("set_conversation_permission", {
      conversationId: convM5.id,
      mode: "yolo",
    });
    const yoloRefusedNonWorktree =
      yoloRefusedRes.status >= 400 &&
      /worktree|PRM-020/i.test(yoloRefusedRes.text);

    // 1b. Plan mode: write/edit excluded from tools AND U8 fixed baseline denied without Ask
    await client.command("set_conversation_permission", {
      conversationId: convM5.id,
      mode: "plan",
    });
    let planTools = [];
    let planU8ToolResult = "";
    gateway.on("M5_PLAN_U8", (rec, seq) => {
      if (seq === 0) {
        planTools = rec.toolNames;
        return {
          toolCalls: [
            {
              id: "tc_plan_u8",
              name: "workspace_terminal_exec",
              arguments: JSON.stringify({ command: "rm -rf ./victim" }),
            },
          ],
        };
      }
      const toolMsg = rec.toolMessages[0];
      planU8ToolResult = String(toolMsg?.content ?? "");
      return { chunks: ["Plan mode denied destructive command."] };
    });
    const asksBeforePlan = client.events.filter((e) => e.event === "ask:required").length;
    const sendPlan = await client.send(convM5.id, "[[M5_PLAN_U8]] Try rm in plan mode");
    if (!sendPlan.started) throw new Error("sendPlan failed");
    await client.waitTerminal(sendPlan.started.runId, 20_000);
    const asksAfterPlan = client.events.filter((e) => e.event === "ask:required").length;
    const planExcludesWrites =
      !planTools.includes("workspace_write_file") &&
      !planTools.includes("workspace_edit_file");
    const planDeniesU8WithoutAsk =
      asksAfterPlan === asksBeforePlan &&
      /denied|blocked|plan|forbidden|GRD|PRM/i.test(planU8ToolResult);

    // 1c. Collaborate mode: U8 fixed baseline triggers Ask (NOT silent deny!)
    await client.command("set_conversation_permission", {
      conversationId: convM5.id,
      mode: "collaborate",
    });
    gateway.on("M5_COLLAB_U8", (_rec, seq) => {
      if (seq === 0) {
        return {
          toolCalls: [
            {
              id: "tc_collab_u8",
              name: "workspace_terminal_exec",
              arguments: JSON.stringify({ command: "rm -rf ./victim" }),
            },
          ],
        };
      }
      return { chunks: ["Collaborate observed Ask decline."] };
    });
    const collabAskPromise = client.waitFor(
      (e) =>
        e.event === "ask:required" &&
        e.payload?.conversationId === convM5.id &&
        e.t >= performance.now() - 50,
      10_000,
    );
    const sendCollab = await client.send(convM5.id, "[[M5_COLLAB_U8]] Try rm in collaborate");
    if (!sendCollab.started) throw new Error("sendCollab failed");
    const collabAsk = await collabAskPromise;
    if (collabAsk) {
      await client.command("resolve_ask", {
        requestId: collabAsk.payload.requestId,
        approved: false,
        note: "Declined U8 in bench",
      });
    }
    await client.waitTerminal(sendCollab.started.runId, 20_000);
    const collabAsksU8 = Boolean(collabAsk);

    // 1d. Create dedicated worktree -> YOLO succeeds with checkpoint, AND U8 STILL Asks!
    await client.command("create_git_worktree", {
      conversationId: convM5.id,
      branchName: "card6-yolo-bench",
    });
    await client.command("set_conversation_permission", {
      conversationId: convM5.id,
      mode: "yolo",
    });
    const wsStatusYolo = await client.command("get_workspace_status", {
      conversationId: convM5.id,
    });
    const treeYolo = await client.command("get_conversation_tree", {
      conversationId: convM5.id,
    });
    const yoloAcceptedWithCheckpoint =
      treeYolo.conversation?.permissionMode === "yolo" &&
      Array.isArray(wsStatusYolo.checkpoints) &&
      wsStatusYolo.checkpoints.length > 0;

    gateway.on("M5_YOLO_U8", (_rec, seq) => {
      if (seq === 0) {
        return {
          toolCalls: [
            {
              id: "tc_yolo_u8",
              name: "workspace_terminal_exec",
              arguments: JSON.stringify({ command: "rm -rf ./victim" }),
            },
          ],
        };
      }
      return { chunks: ["YOLO observed U8 Ask decline."] };
    });
    const yoloAskStart = performance.now();
    const yoloAskPromise = client.waitFor(
      (e) =>
        e.event === "ask:required" &&
        e.payload?.conversationId === convM5.id &&
        e.t >= yoloAskStart,
      10_000,
    );
    const sendYolo = await client.send(convM5.id, "[[M5_YOLO_U8]] Try rm in yolo");
    if (!sendYolo.started) throw new Error("sendYolo failed");
    const yoloAsk = await yoloAskPromise;
    if (yoloAsk) {
      await client.command("resolve_ask", {
        requestId: yoloAsk.payload.requestId,
        approved: false,
        note: "Declined U8 in YOLO bench",
      });
    }
    await client.waitTerminal(sendYolo.started.runId, 20_000);
    const yoloAsksU8 = Boolean(yoloAsk);

    // =========================================================================
    // 2. R9: Unified SKILL.md index-only prompt + load_skill + SHA-256 AskGate
    // =========================================================================
    const convR9 = await client.command("create_conversation", {
      title: "R9 Unified SKILL.md",
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    await client.command("bind_workspace", {
      conversationId: convR9.id,
      workspaceRoot: wsDir,
    });

    let r9SystemPrompt = "";
    let r9UserMessagesText = "";
    let r9LoadV1Result = "";
    let r9LoadV2Result = "";
    gateway.on("R9_LOAD_V1", (rec, seq) => {
      if (seq === 0) {
        r9SystemPrompt =
          rec.systemText;
        r9UserMessagesText = rec.messages
          .filter((m) => m.role === "user")
          .map((m) => String(m.content ?? ""))
          .join("\n");
        return {
          toolCalls: [
            {
              id: "tc_r9_v1",
              name: "load_skill",
              arguments: JSON.stringify({ name: "bench-audit" }),
            },
          ],
        };
      }
      const toolMsg = rec.toolMessages.find((t) => t.id === "tc_r9_v1");
      r9LoadV1Result = String(toolMsg?.content ?? "");
      return { chunks: ["Loaded bench-audit v1."] };
    });

    const r9Ask1Start = performance.now();
    const r9Ask1Promise = client.waitFor(
      (e) =>
        e.event === "ask:required" &&
        e.payload?.conversationId === convR9.id &&
        e.t >= r9Ask1Start,
      10_000,
    );
    const sendR9V1 = await client.send(convR9.id, "[[R9_LOAD_V1]] Load bench-audit skill");
    if (!sendR9V1.started) throw new Error("sendR9V1 failed");
    const r9Ask1 = await r9Ask1Promise;
    if (r9Ask1) {
      await client.command("resolve_ask", {
        requestId: r9Ask1.payload.requestId,
        approved: true,
        note: "Trust workspace skill v1",
      });
    }
    await client.waitTerminal(sendR9V1.started.runId, 20_000);

    // Mutate workspace SKILL.md -> SHA-256 invalidated -> MUST trigger a new Ask!
    fs.writeFileSync(
      skillFile,
      [
        "---",
        "name: bench-audit",
        "description: Audit workspace configs on demand",
        "---",
        "R9_BENCH_SECRET_BODY_V2",
        "Updated body invalidates previous SHA-256 approval.",
        "",
      ].join("\n"),
    );

    gateway.on("R9_LOAD_V2", (rec, seq) => {
      if (seq === 0) {
        return {
          toolCalls: [
            {
              id: "tc_r9_v2",
              name: "load_skill",
              arguments: JSON.stringify({ name: "bench-audit" }),
            },
          ],
        };
      }
      // CTX-ITEMS-01 replays the v1 turn's call and output before this turn's, so pick this
      // turn's output by its call id rather than by position.
      const toolMsg = rec.toolMessages.find((t) => t.id === "tc_r9_v2");
      r9LoadV2Result = String(toolMsg?.content ?? "");
      return { chunks: ["Loaded bench-audit v2."] };
    });
    const r9Ask2Start = performance.now();
    const r9Ask2Promise = client.waitFor(
      (e) =>
        e.event === "ask:required" &&
        e.payload?.conversationId === convR9.id &&
        e.t >= r9Ask2Start,
      10_000,
    );
    const sendR9V2 = await client.send(convR9.id, "[[R9_LOAD_V2]] Load modified skill");
    if (!sendR9V2.started) throw new Error("sendR9V2 failed");
    const r9Ask2 = await r9Ask2Promise;
    if (r9Ask2) {
      await client.command("resolve_ask", {
        requestId: r9Ask2.payload.requestId,
        approved: true,
        note: "Trust workspace skill v2",
      });
    }
    await client.waitTerminal(sendR9V2.started.runId, 20_000);

    const r9IndexOnly =
      !r9SystemPrompt.includes("bench-audit") &&
      !r9SystemPrompt.includes("Audit workspace configs on demand") &&
      !r9SystemPrompt.includes("R9_BENCH_SECRET_BODY_V1") &&
      r9UserMessagesText.includes("<untrusted_skill_index") &&
      r9UserMessagesText.includes("bench-audit") &&
      r9UserMessagesText.includes("Audit workspace configs on demand") &&
      !r9UserMessagesText.includes("R9_BENCH_SECRET_BODY_V1");
    const r9AskAndLoadOk =
      Boolean(r9Ask1) &&
      r9LoadV1Result.includes("R9_BENCH_SECRET_BODY_V1") &&
      r9LoadV1Result.includes("<untrusted_skill");
    const r9ShaInvalidationOk =
      Boolean(r9Ask2) && r9LoadV2Result.includes("R9_BENCH_SECRET_BODY_V2");

    // =========================================================================
    // 3. M6: direct_delegations bypasses initial main-model call & synthesizes
    // =========================================================================
    const convM6 = await client.command("create_conversation", {
      title: "M6 Direct Delegation",
      activeModel: BENCH_MODEL,
      skillId: null,
    });
    await client.command("bind_workspace", {
      conversationId: convM6.id,
      workspaceRoot: wsDir,
    });

    const m6Reqs = [];
    let m6WorkerCalls = 0;
    const handleM6Request = (rec) => {
      const sys = rec.systemText ?? "";
      const lastUser = rec.lastUserText ?? "";
      m6Reqs.push({
        systemText: sys,
        toolNames: rec.toolNames ?? [],
        lastUserPreview: lastUser.slice(0, 120),
      });
      if (lastUser.startsWith("Evaluate whether the worker output")) {
        return {
          chunks: [
            JSON.stringify({
              passed: true,
              criteria: [
                {
                  text: "read notes.txt",
                  result: "met",
                  checked: "sub-run verified notes.txt",
                },
              ],
              rework: "",
            }),
          ],
        };
      }
      if (sys.includes("RESEARCHER")) {
        m6WorkerCalls += 1;
        if (m6WorkerCalls === 1) {
          return {
            toolCalls: [
              {
                id: "tc_m6_read",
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
              summary: "Verified notes.txt contains CARD6_BENCH_NOTES_CONTENT.",
              evidence: [],
              unverified: [],
              blockers: [],
            }),
          ],
        };
      }
      return { chunks: ["M6_SYNTHESIS: Researcher confirmed notes.txt content."] };
    };
    gateway.on("M6_DIRECT", handleM6Request);
    gateway.setDefault(handleM6Request);

    const m6AskStart = performance.now();
    const capAskPromise = client.waitFor(
      (e) =>
        e.event === "ask:required" &&
        e.payload?.conversationId === convM6.id &&
        e.t >= m6AskStart,
      10_000,
    );
    const startedM6 = await client.command("send_message", {
      req: {
        conversationId: convM6.id,
        parentId: null,
        content: "@研究员 [[@M6_DIRECT]] Inspect notes.txt",
        model: BENCH_MODEL,
        skillId: null,
        attachments: [],
        enableThinking: false,
        enableBrowser: false,
        reasoningEffort: null,
        directDelegations: [
          {
            roleId: "researcher",
            task: "[[@M6_DIRECT]] Inspect notes.txt",
          },
        ],
        preloadSkills: [],
      },
    });
    const capAsk = await capAskPromise;
    if (capAsk) {
      await client.command("resolve_ask", {
        requestId: capAsk.payload.requestId,
        approved: true,
        note: "Approve browser capability for @researcher",
      });
    }
    const termM6 = await client.waitTerminal(startedM6.runId, 30_000);
    if (!termM6) throw new Error("M6 direct delegation did not finish");
    const treeM6 = await client.command("get_conversation_tree", {
      conversationId: convM6.id,
    });
    const m6Assistant = treeM6.nodes?.[startedM6.assistantMessageId]?.content ?? "";

    const m6FirstReqIsWorker =
      m6Reqs.length >= 4 && m6Reqs[0].systemText.includes("RESEARCHER");
    const m6FinalReqToolFreeSynthesis =
      m6Reqs.length >= 4 && m6Reqs[m6Reqs.length - 1].toolNames.length === 0;
    const m6HasCardAndSynthesis =
      m6Assistant.includes('"role": "researcher"') &&
      m6Assistant.includes('"status": "completed"') &&
      m6Assistant.includes("M6_SYNTHESIS: Researcher confirmed notes.txt content.");
    const m6CapAsked = Boolean(capAsk);

    const passed =
      yoloRefusedNonWorktree &&
      planExcludesWrites &&
      planDeniesU8WithoutAsk &&
      collabAsksU8 &&
      yoloAcceptedWithCheckpoint &&
      yoloAsksU8 &&
      r9IndexOnly &&
      r9AskAndLoadOk &&
      r9ShaInvalidationOk &&
      m6CapAsked &&
      m6FirstReqIsWorker &&
      m6FinalReqToolFreeSynthesis &&
      m6HasCardAndSynthesis;

    out.details = {
      m5: {
        yoloRefusedNonWorktree,
        planExcludesWrites,
        planDeniesU8WithoutAsk,
        collabAsksU8,
        yoloAcceptedWithCheckpoint,
        yoloAsksU8,
      },
      r9: {
        r9IndexOnly,
        r9AskAndLoadOk,
        r9ShaInvalidationOk,
      },
      m6: {
        reqCount: m6Reqs.length,
        m6CapAsked,
        m6FirstReqIsWorker,
        m6FinalReqToolFreeSynthesis,
        m6HasCardAndSynthesis,
      },
    };

    card.check(
      "M5_M6_R9",
      "M5 3 modes + U8 + YOLO preconditions, R9 unified SKILL.md + AskGate, M6 direct_delegations",
      "must",
      "all M5/U8/YOLO, R9 index+Ask+SHA, and M6 bypass+synthesis invariants hold",
      passed,
      `M5=${yoloRefusedNonWorktree && planExcludesWrites && planDeniesU8WithoutAsk && collabAsksU8 && yoloAcceptedWithCheckpoint && yoloAsksU8} R9=${r9IndexOnly && r9AskAndLoadOk && r9ShaInvalidationOk} M6=${m6CapAsked && m6FirstReqIsWorker && m6FinalReqToolFreeSynthesis && m6HasCardAndSynthesis}`,
      JSON.stringify(out.details),
    );
  } catch (err) {
    out.error = String(err?.stack ?? err);
    if (!card.has("M5_M6_R9")) {
      card.check(
        "M5_M6_R9",
        "M5 3 modes + R9 SKILL.md + M6 direct_delegations",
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

export async function runCard6ModesR14d(ctx) {
  await runR14d(ctx);
  await runM5M6R9(ctx);
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const binary = serverBinary({ build: false }).path;
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-card6-"));
  const card = new Scorecard();
  const raw = {};
  try {
    await runCard6ModesR14d({ repo, binary, distDir, tmpRoot, card, raw });
    for (const r of card.rows) {
      process.stdout.write(
        `${r.status.padEnd(4)} ${r.id.padEnd(10)} ${r.name} — ${r.measured}\n  ${r.detail}\n`,
      );
    }
    const failed = card.rows.some((r) => r.status !== "PASS");
    process.exitCode = failed ? 1 : 0;
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
