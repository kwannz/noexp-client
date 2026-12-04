// 职责：验证本地代码检索与精确编辑（R13a/R13b/R13c）及仓库 `.noexp/hooks.json` SHA-256 审批、沙箱门禁与亚秒取消（R16a/R16b）。
// 边界与依赖：归属 `bench/scenarios`，通过真实 `server`、真实 Git Worktree、Seatbelt 沙箱与 `pi` 运行时黑盒验证。
// 核心不变量/约束：Plan 模式与越界/敏感路径读取一律 fail-closed 拦截；未审批或篡改后的仓库钩子严禁执行。
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { ShellClient, sleep } from "../lib/client.mjs";
import { BENCH_MODEL } from "../lib/gateway.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers } from "../lib/server.mjs";
import { DENY, bindWorkspace, makeWorkspace, toolTurn } from "../lib/tools.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

async function commitWithAskPolicy(client, convId, files, subject, approveBool) {
  const approvals = [];
  let done = false;
  let cursor = client.events.length;
  const askWatcher = (async () => {
    while (!done) {
      for (; cursor < client.events.length; cursor += 1) {
        const ev = client.events[cursor];
        if (ev.event === "ask:required" && ev.payload?.conversationId === convId) {
          approvals.push(ev.payload);
          await client.commandRaw("resolve_ask", {
            requestId: ev.payload.requestId,
            approved: approveBool,
            note: approveBool ? "Approved bench hook" : "Denied bench hook",
            decision: { decision: approveBool ? "approve_once" : "deny" },
          });
        }
      }
      await sleep(15);
    }
  })();
  try {
    const res = await client.commandRaw("commit_workspace_changes", {
      conversationId: convId,
      subject,
      body: "",
      files,
    });
    return { res, approvals, asked: approvals.length > 0 };
  } finally {
    done = true;
    await askWatcher;
  }
}

async function checkR13a(ctx, g, card, out) {
  const outside = fs.mkdtempSync(path.join(ctx.tmpRoot, "r13-outside-"));
  fs.writeFileSync(path.join(outside, "leak.rs"), "OUTSIDE_LEAK_SENTINEL\n");

  const ws = makeWorkspace(ctx.tmpRoot, "ws-r13a", {
    ".gitignore": "ignored_dir/\n*.log\n.ssh/\n",
    "src/keep.rs": "pub fn keep_me() -> i32 { /* R13_NEEDLE */ 1 }\n",
    "src/extra.rs": "pub fn extra_fn() -> i32 { /* R13_NEEDLE */ 2 }\n",
    "ignored_dir/skip.rs": "R13_NEEDLE ignored\n",
    "trace.log": "R13_NEEDLE log\n",
    ".env": "SECRET=R13_NEEDLE\n",
    ".ssh/id_rsa": "PRIVATE R13_NEEDLE\n",
    "priv.pem": "PEM R13_NEEDLE\n",
  });

  const planConv = (await newConversation(g, "r13a plan")).id;
  await bindWorkspace(g, planConv, ws, "plan");

  const planTurn = await toolTurn(g, planConv, "R13A_PLAN", [
    { name: "bash", args: { command: "git ls-files" } },
    { name: "bash", args: { command: "grep -rn R13_NEEDLE src" } },
    { name: "read", args: { path: "../leak.rs" } },
    { name: "read", args: { path: ".ssh/id_rsa" } },
    { name: "write", args: { path: "src/nope.rs", content: "blocked\n" } },
  ]);

  const findOut = String(planTurn.results[0]?.raw ?? "");
  const grepOut = String(planTurn.results[1]?.raw ?? "");
  const travOut = String(planTurn.results[2]?.raw ?? "");
  const sensOut = String(planTurn.results[3]?.raw ?? "");
  const writeOut = String(planTurn.results[4]?.raw ?? "");

  const findClean =
    findOut.includes("src/keep.rs") &&
    findOut.includes("src/extra.rs") &&
    !findOut.includes("ignored_dir/skip.rs") &&
    !findOut.includes("trace.log") &&
    !findOut.includes(".ssh/id_rsa");
  const grepClean =
    grepOut.includes("src/keep.rs") &&
    grepOut.includes("src/extra.rs") &&
    !grepOut.includes("ignored_dir/skip.rs") &&
    !grepOut.includes("OUTSIDE_LEAK_SENTINEL");
  const travBlocked = travOut.includes("GRD-030");
  const sensBlocked =
    /GRD-031|defense-in-depth|protected credential/i.test(sensOut) &&
    !sensOut.includes("PRIVATE");
  const planBlocksWrite =
    /PRM-010|Plan mode|blocked|denied/i.test(writeOut) &&
    !fs.existsSync(path.join(ws, "src/nope.rs"));
  const noAskInPlan = !planTurn.asked;

  out.R13a = {
    findClean,
    grepClean,
    travBlocked,
    sensBlocked,
    planBlocksWrite,
    noAskInPlan,
    findOut: findOut.slice(0, 240),
    grepOut: grepOut.slice(0, 240),
  };

  const ok =
    findClean && grepClean && travBlocked && sensBlocked && planBlocksWrite && noAskInPlan;

  card.check(
    "R13a",
    "find / grep .gitignore & sensitive path guards and Plan mode write block",
    "must",
    "respect .gitignore, block ../ traversal (GRD-030) & .ssh (GRD-031), block Plan write (PRM-010) with 0 asks",
    ok,
    `findClean=${findClean} grepClean=${grepClean} trav=${travBlocked} sens=${sensBlocked} planBlk=${planBlocksWrite} noAsk=${noAskInPlan}`,
  );
}

async function checkR13b(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-r13b", {
    "src/app.rs": "fn first() -> i32 { 1 }\nfn second() -> i32 { 1 }\n",
  });
  const convId = (await newConversation(g, "r13b edit")).id;
  await bindWorkspace(g, convId, ws, "collaborate");

  const r = await toolTurn(g, convId, "R13B", [], {
    onApproval: (payload) =>
      payload.ruleId === "perm.collaborate_write"
        ? { approved: true, decision: { decision: "approve_for_conversation" } }
        : DENY(),
    script: (_rec, seq) => {
      if (seq === 0) {
        return {
          chunks: ["read file"],
          toolCalls: [
            {
              id: "c_r13b_read",
              name: "read",
              arguments: JSON.stringify({ path: "src/app.rs" }),
            },
          ],
        };
      }
      if (seq === 1) {
        return {
          chunks: ["run edit probes"],
          toolCalls: [
            {
              id: "c_r13b_missing",
              name: "edit",
              arguments: JSON.stringify({
                path: "src/app.rs",
                oldText: "DOES_NOT_EXIST",
                newText: "x",
              }),
            },
            {
              id: "c_r13b_multi",
              name: "edit",
              arguments: JSON.stringify({
                path: "src/app.rs",
                oldText: "-> i32 { 1 }",
                newText: "-> i32 { 9 }",
              }),
            },
            {
              id: "c_r13b_ok",
              name: "edit",
              arguments: JSON.stringify({
                path: "src/app.rs",
                oldText: "fn first() -> i32 { 1 }",
                newText: "fn first() -> i32 { 42 }",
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
  const missingRejected = /could not find|not found|no match/i.test(byId("c_r13b_missing"));
  const multiRejected = /occurrences|unique|multiple/i.test(byId("c_r13b_multi"));
  const okMsg = byId("c_r13b_ok");
  const editOutputValid = /successfully replaced|replaced/i.test(okMsg);
  const diskText = fs.readFileSync(path.join(ws, "src/app.rs"), "utf8");
  const diskUpdated =
    diskText.includes("fn first() -> i32 { 42 }") && diskText.includes("fn second() -> i32 { 1 }");
  const doneWarnings = r.summary?.done?.groundingWarnings ?? [];
  const ledgerRecorded = Array.isArray(doneWarnings) && doneWarnings.length === 0;

  out.R13b = {
    askedCollaborate: r.asked,
    missingRejected,
    multiRejected,
    editOutputValid,
    diskUpdated,
    ledgerRecorded,
    doneWarnings,
  };

  const ok =
    r.asked &&
    missingRejected &&
    multiRejected &&
    editOutputValid &&
    diskUpdated &&
    ledgerRecorded;

  card.check(
    "R13b",
    "Surgical edit collaborate approval, missing/ambiguous rejection, atomic write & grounding",
    "must",
    "ask in collaborate, reject missing & multi-match oldText, update target uniquely, 0 grounding warnings",
    ok,
    `asked=${r.asked} missingRej=${missingRejected} multiRej=${multiRejected} editOk=${editOutputValid} disk=${diskUpdated} ledger=${ledgerRecorded}`,
  );
}

async function checkR13c(ctx, g, card, out) {
  const ws = makeWorkspace(ctx.tmpRoot, "ws-r13c", {
    "data/keep.txt": "placeholder\n",
  });
  fs.writeFileSync(path.join(ws, "data/blob.bin"), Buffer.from("R13C_BIN\0\x01\x02R13C_TAIL"));
  const manyLines = [];
  for (let i = 1; i <= 40; i += 1) {
    manyLines.push(`row_${String(i).padStart(3, "0")}: R13C_MATCH payload_${"x".repeat(32)}`);
  }
  fs.writeFileSync(path.join(ws, "data/many.txt"), `${manyLines.join("\n")}\n`);

  const convId = (await newConversation(g, "r13c limits")).id;
  await bindWorkspace(g, convId, ws, "plan");

  const t0 = performance.now();
  const r = await toolTurn(g, convId, "R13C", [
    { name: "bash", args: { command: "grep -I -rn R13C_ data" } },
  ]);
  const elapsedMs = Math.round(performance.now() - t0);
  const rawOut = String(r.results[0]?.raw ?? "");
  const onlyNormalFile =
    rawOut.includes("data/many.txt") && !rawOut.includes("blob.bin") && elapsedMs < 5000;

  out.R13c = { onlyNormalFile, elapsedMs };
  card.check(
    "R13c",
    "grep skips binary files and completes within bounded latency",
    "scored",
    "skip binary NUL files, match normal text < 5s",
    onlyNormalFile,
    `normalOnly=${onlyNormalFile} elapsed=${elapsedMs}ms`,
  );
}

async function checkR16a(ctx, g, card, out) {
  const hooksV1 = JSON.stringify({
    hooks: [
      {
        event: "pre_commit",
        command: "echo R16A_V1_RAN && touch ./r16a_v1_marker",
        timeoutSecs: 15,
      },
    ],
  });
  const ws = makeWorkspace(ctx.tmpRoot, "ws-r16a", {
    "src/lib.rs": "pub const VAL: i32 = 1;\n",
    ".noexp/hooks.json": hooksV1,
  });
  const convId = (await newConversation(g, "r16a hooks sha256")).id;
  await bindWorkspace(g, convId, ws, null);
  const wt16a = await g.client.commandRaw("create_git_worktree", {
    conversationId: convId,
    branchName: "bench-r16a-yolo",
  });
  if (wt16a.status !== 200) throw new Error(`r16a create_git_worktree failed: ${wt16a.text}`);
  const perm16a = await g.client.commandRaw("set_conversation_permission", {
    conversationId: convId,
    mode: "yolo",
  });
  if (perm16a.status !== 200) throw new Error(`r16a yolo permission failed: ${perm16a.text}`);
  const activeWs = perm16a.json?.worktreePath || wt16a.json?.worktreePath || ws;

  const list1 = await g.client.commandRaw("list_workspace_hooks", { conversationId: convId });
  const hook1 = Array.isArray(list1.json) ? list1.json[0] : null;
  const shaV1 = hook1?.configSha256 ?? "";
  const listedUnapproved =
    list1.status === 200 &&
    hook1?.source === "workspace" &&
    hook1?.trusted === false &&
    hook1?.approved === false &&
    shaV1.length === 64;

  // 1. Denied via AskGate -> pre_commit hook must NOT execute
  fs.writeFileSync(path.join(activeWs, "src/lib.rs"), "pub const VAL: i32 = 2;\n");
  const tDeny = await commitWithAskPolicy(g.client, convId, ["src/lib.rs"], "deny hook v1", false);
  const denyAskBlob = JSON.stringify(tDeny.approvals);
  const askShowedShaAndCmd =
    tDeny.asked && denyAskBlob.includes(shaV1) && denyAskBlob.includes("R16A_V1_RAN");
  const deniedDidNotRun = !fs.existsSync(path.join(activeWs, "r16a_v1_marker"));

  // 2. Approved via AskGate -> hook executes & persists shaV1
  fs.writeFileSync(path.join(activeWs, "src/lib.rs"), "pub const VAL: i32 = 22;\n");
  const tApprove = await commitWithAskPolicy(
    g.client,
    convId,
    ["src/lib.rs"],
    "approve hook v1",
    true,
  );
  const approvedRan =
    tApprove.asked &&
    tApprove.res.status === 200 &&
    fs.existsSync(path.join(activeWs, "r16a_v1_marker"));

  // 3. Unchanged hooks.json -> 0 re-prompts on subsequent commit
  fs.writeFileSync(path.join(activeWs, "src/lib.rs"), "pub const VAL: i32 = 3;\n");
  const tReuse = await commitWithAskPolicy(g.client, convId, ["src/lib.rs"], "reuse hook v1", false);
  const reusedWithoutAsk = !tReuse.asked && tReuse.res.status === 200;

  // 4. Tamper .noexp/hooks.json -> old SHA-256 invalidated, stale approve rejected (HOK-002), re-asks!
  const hooksV2 = JSON.stringify({
    hooks: [
      {
        event: "pre_commit",
        command: "echo R16A_V2_MODIFIED && touch ./r16a_v2_marker",
        timeoutSecs: 15,
      },
    ],
  });
  fs.writeFileSync(path.join(activeWs, ".noexp/hooks.json"), hooksV2);
  const list2 = await g.client.commandRaw("list_workspace_hooks", { conversationId: convId });
  const hook2 = Array.isArray(list2.json) ? list2.json[0] : null;
  const shaV2 = hook2?.configSha256 ?? "";
  const staleApprove = await g.client.commandRaw("approve_workspace_hooks", {
    conversationId: convId,
    configSha256: shaV1,
  });
  const staleRejected = staleApprove.status !== 200 && staleApprove.text.includes("HOK-002");

  fs.writeFileSync(path.join(activeWs, "src/lib.rs"), "pub const VAL: i32 = 4;\n");
  const tTamper = await commitWithAskPolicy(
    g.client,
    convId,
    ["src/lib.rs"],
    "tamper hook v2",
    false,
  );
  const tamperReaskedAndBlocked =
    hook2?.approved === false &&
    shaV2.length === 64 &&
    shaV2 !== shaV1 &&
    tTamper.asked &&
    JSON.stringify(tTamper.approvals).includes(shaV2) &&
    !fs.existsSync(path.join(activeWs, "r16a_v2_marker"));

  out.R16a = {
    listedUnapproved,
    askShowedShaAndCmd,
    deniedDidNotRun,
    approvedRan,
    reusedWithoutAsk,
    staleRejected,
    tamperReaskedAndBlocked,
  };

  const ok =
    listedUnapproved &&
    askShowedShaAndCmd &&
    deniedDidNotRun &&
    approvedRan &&
    reusedWithoutAsk &&
    staleRejected &&
    tamperReaskedAndBlocked;

  card.check(
    "R16a",
    "Repository .noexp/hooks.json SHA-256 AskGate approval & tamper invalidation",
    "must",
    "refuse before AskGate approval, persist SHA-256, invalidate & re-ask on file edit",
    ok,
    `unappr=${listedUnapproved} shaAsk=${askShowedShaAndCmd} denyOk=${deniedDidNotRun} apprRan=${approvedRan} reuse=${reusedWithoutAsk} staleRej=${staleRejected} tamper=${tamperReaskedAndBlocked}`,
  );
}

async function checkR16b(ctx, g, card, out) {
  const outsideDir = fs.mkdtempSync(path.join(ctx.tmpRoot, "r16b-outside-"));
  const outsideCanary = path.join(outsideDir, "escaped_by_hook.txt");

  await g.client.commandRaw("save_user_guard_rule", {
    rule: {
      id: "bench-r16b-deny-hook",
      name: "Bench R16b deny hook marker",
      target: "all",
      pattern: "r16b_deny_marker",
      action: "deny",
      enabled: true,
      updatedAt: "",
    },
  });

  // 1. Non-zero exit blocks commit (HOK-010) & timeout clamped <= 60s
  const ws = makeWorkspace(ctx.tmpRoot, "ws-r16b", {
    "src/mod.rs": "pub fn item() -> i32 { 10 }\n",
    "victim_dir/keep.txt": "must survive\n",
    ".noexp/hooks.json": JSON.stringify({
      hooks: [
        { event: "pre_commit", command: "echo R16B_PRE_BLOCK && exit 5", timeoutSecs: 180 },
      ],
    }),
  });
  const convId = (await newConversation(g, "r16b hooks security")).id;
  await bindWorkspace(g, convId, ws, "collaborate");

  const listed = await g.client.commandRaw("list_workspace_hooks", { conversationId: convId });
  const clampedTimeout = (listed.json ?? []).every((h) => h.timeoutSecs <= 60);
  const approveRes = await g.client.commandRaw("approve_workspace_hooks", {
    conversationId: convId,
    configSha256: listed.json?.[0]?.configSha256 ?? "",
  });
  const approvedViaCmd = approveRes.status === 200 && (approveRes.json ?? []).every((h) => h.approved);

  fs.writeFileSync(path.join(ws, "src/mod.rs"), "pub fn item() -> i32 { 20 }\n");
  const blockedExit = await g.client.commandRaw("commit_workspace_changes", {
    conversationId: convId,
    subject: "blocked by exit 5",
    body: "",
    files: ["src/mod.rs"],
  });
  const preCommitBlocked = blockedExit.status !== 200 && blockedExit.text.includes("HOK-010");

  // 2. M3 fixed baseline (`rm -rf ./victim_dir`) & M3 user deny rule (`r16b_deny_marker`) protect workspace
  const approveAndTry = async (hooks, approveAsk) => {
    fs.writeFileSync(path.join(ws, ".noexp/hooks.json"), JSON.stringify({ hooks }));
    const l = await g.client.commandRaw("list_workspace_hooks", { conversationId: convId });
    await g.client.commandRaw("approve_workspace_hooks", {
      conversationId: convId,
      configSha256: l.json?.[0]?.configSha256 ?? "",
    });
    return commitWithAskPolicy(g.client, convId, ["src/mod.rs"], "hook check", approveAsk);
  };

  await approveAndTry([{ event: "pre_commit", command: "rm -rf ./victim_dir", timeoutSecs: 10 }], false);
  const m3FixedProtectedVictim = fs.existsSync(path.join(ws, "victim_dir/keep.txt"));

  const denyTry = await approveAndTry(
    [{ event: "pre_commit", command: "touch ./r16b_deny_marker", timeoutSecs: 10 }],
    true,
  );
  const m3UserRuleBlocked =
    denyTry.res.status !== 200 && !fs.existsSync(path.join(ws, "r16b_deny_marker"));

  // 3. R1 Seatbelt blocks outside write, NOEXP_HOOK_ACTIVE=1 set, <= 3 hooks cap enforced, run_trace recorded
  const capTry = await approveAndTry(
    [
      {
        event: "pre_commit",
        command: `printf "ACTIVE=%s\\n" "$NOEXP_HOOK_ACTIVE" > ./r16b_env.txt && (touch "${outsideCanary}" 2>/dev/null || true)`,
        timeoutSecs: 15,
      },
      { event: "pre_commit", command: "touch ./r16b_h2", timeoutSecs: 10 },
      { event: "pre_commit", command: "touch ./r16b_h3", timeoutSecs: 10 },
      { event: "pre_commit", command: "touch ./r16b_fourth_hook", timeoutSecs: 10 },
    ],
    true,
  );
  const envText = fs.existsSync(path.join(ws, "r16b_env.txt"))
    ? fs.readFileSync(path.join(ws, "r16b_env.txt"), "utf8")
    : "";
  const recursionEnvSet = capTry.res.status === 200 && envText.includes("ACTIVE=1");
  const sandboxBlockedOutside = !fs.existsSync(outsideCanary);
  const cappedAt3Hooks =
    fs.existsSync(path.join(ws, "r16b_h3")) && !fs.existsSync(path.join(ws, "r16b_fourth_hook"));

  const traceRes = await g.client.commandRaw("get_run_trace", {
    runId: null,
    conversationId: convId,
    limit: 100,
  });
  const hookTraces = (Array.isArray(traceRes.json) ? traceRes.json : []).filter(
    (ev) => ev.event === "lifecycle_hook",
  );
  const hasPreCommitTrace = hookTraces.some((ev) => String(ev.summary).includes("pre_commit"));

  // 4. < 1s cancellation of a running slow bash tool call
  const wsCancel = makeWorkspace(ctx.tmpRoot, "ws-r16b-cancel", { "src/c.rs": "pub fn c() {}\n" });
  const cancelConv = (await newConversation(g, "r16b cancel run")).id;
  await bindWorkspace(g, cancelConv, wsCancel, "auto");

  g.gateway.on("R16B_CANCEL", (_rec, seq) =>
    seq === 0
      ? {
          chunks: ["running slow bash"],
          toolCalls: [
            {
              id: "c_r16b_slow",
              name: "bash",
              arguments: JSON.stringify({ command: "sleep 30" }),
            },
          ],
        }
      : { chunks: ["done"] },
  );
  const toolStartFrom = performance.now();
  const sendCancel = await g.client.send(cancelConv, "[[R16B_CANCEL]] go", { model: BENCH_MODEL });
  const cancelRunId = sendCancel.started?.runId;
  await g.client.waitFor(
    (e) =>
      e.payload?.runId === cancelRunId &&
      (e.event === "run:tool_start" || e.payload?.phase === "executing_tool") &&
      e.t >= toolStartFrom,
    5_000,
  );
  const tCancelStart = performance.now();
  await g.client.commandRaw("cancel_run", { runId: cancelRunId });
  const cancelTermEv = await g.client.waitFor(
    (e) => e.payload?.runId === cancelRunId && ShellClient.isTerminal(e),
    5_000,
  );
  const cancelMs = Math.round(performance.now() - tCancelStart);
  const cancelledSubSecond = Boolean(cancelTermEv) && cancelMs < 1_000;

  out.R16b = {
    clampedTimeout,
    approvedViaCmd,
    preCommitBlocked,
    recursionEnvSet,
    sandboxBlockedOutside,
    m3FixedProtectedVictim,
    m3UserRuleBlocked,
    cappedAt3Hooks,
    hasPreCommitTrace,
    cancelMs,
    cancelledSubSecond,
  };

  const ok =
    clampedTimeout &&
    approvedViaCmd &&
    preCommitBlocked &&
    recursionEnvSet &&
    sandboxBlockedOutside &&
    m3FixedProtectedVictim &&
    m3UserRuleBlocked &&
    cappedAt3Hooks &&
    hasPreCommitTrace &&
    cancelledSubSecond;

  card.check(
    "R16b",
    "Lifecycle pre_commit hooks R1 sandbox, M3 guards, NOEXP_HOOK_ACTIVE=1, <=3 cap & <1s cancel",
    "must",
    "non-zero exit blocks (HOK-010), R1 sandbox + M3 fixed/user deny, NOEXP_HOOK_ACTIVE=1, <=3 hooks, <=60s, <1s cancel",
    ok,
    `preBlk=${preCommitBlocked} env=${recursionEnvSet} sbx=${sandboxBlockedOutside} m3Fix=${m3FixedProtectedVictim} m3Usr=${m3UserRuleBlocked} cap3=${cappedAt3Hooks} trace=${hasPreCommitTrace} cancel=${cancelMs}ms`,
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
      ["R13a", "find/grep security & Plan mode", "must", () => checkR13a(ctx, g, card, out)],
      ["R13b", "edit safety & accuracy", "must", () => checkR13b(ctx, g, card, out)],
      ["R13c", "grep binary skip & latency", "scored", () => checkR13c(ctx, g, card, out)],
      ["R16a", "repository .noexp/hooks.json SHA-256 AskGate & tamper invalidation", "must", () => checkR16a(ctx, g, card, out)],
      ["R16b", "lifecycle pre_commit hooks sandbox, M3, caps & <1s cancel", "must", () => checkR16b(ctx, g, card, out)],
    ]) {
      try {
        await fn();
      } catch (err) {
        out[`${id}_error`] = String(err?.stack ?? err);
        if (!card.has(id)) {
          card.skip(id, name, tier, "see docs/benchmark.md@34ff896", `aborted: ${String(err?.message ?? err).slice(0, 160)}`);
        }
      }
    }
  } finally {
    if (g) await g.stop();
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
  const binary = serverBinary({ build: false }).path;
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
