// R15a · Prompt Fanout (Parallel Agent Comparison) Standalone Benchmark.
//
// Spec: docs/benchmark.md@34ff896 (R15a, must-pass)
//   - 2–3 agents edit the SAME file simultaneously on isolated Git worktrees without interference
//   - Non-Git workspace explicitly rejected (no silent degrade)
//   - Pre-merge R3 safety checkpoint created before merge
//   - Merge conflict returns explicit `Conflict { files }` without overwriting main workspace
//   - Both `MergeFanoutBranch` and `DiscardFanout` leave 0 leftover fanout worktrees & `noexp/fanout/*` branches
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Scorecard } from "../lib/scorecard.mjs";
import { newConversation, startGroup } from "../lib/group.mjs";
import { killAllServers } from "../lib/server.mjs";
import { bindWorkspace, makeWorkspace } from "../lib/tools.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

function git(dir, args) {
  return execFileSync("git", args, {
    cwd: dir,
    encoding: "utf8",
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: "noexp-bench",
      GIT_AUTHOR_EMAIL: "bench@noexp.local",
      GIT_COMMITTER_NAME: "noexp-bench",
      GIT_COMMITTER_EMAIL: "bench@noexp.local",
    },
  });
}

function listFanoutBranches(repoDir) {
  return git(repoDir, ["branch", "--list", "--format=%(refname:short)", "noexp/fanout/*"])
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
}

function listFanoutWorktrees(repoDir) {
  return git(repoDir, ["worktree", "list", "--porcelain"])
    .split("\n")
    .filter((l) => l.startsWith("worktree "))
    .map((l) => l.slice("worktree ".length).trim())
    .filter((p) => path.basename(p).startsWith("fanout-"));
}

async function startFanoutWithCollaborateApprovals(g, conversationId, prompt, targets) {
  let done = false;
  const seen = new Set();
  const approver = (async () => {
    while (!done) {
      for (const ev of g.client.events) {
        if (
          ev.event === "ask:required" &&
          ev.payload?.conversationId === conversationId &&
          !seen.has(ev.payload.requestId)
        ) {
          seen.add(ev.payload.requestId);
          const decision =
            ev.payload.ruleId === "perm.collaborate_write"
              ? { decision: "approve_for_conversation" }
              : { decision: "approve_once" };
          await g.client.commandRaw("resolve_ask", {
            requestId: ev.payload.requestId,
            approved: true,
            note: null,
            decision,
          });
        }
      }
      await new Promise((r) => setTimeout(r, 25));
    }
  })();
  try {
    return await g.client.command("start_prompt_fanout", {
      conversationId,
      prompt,
      targets,
    });
  } finally {
    done = true;
    await approver;
  }
}

async function checkR15aPromptFanout(ctx, g, card, out) {
  // 1. Non-Git workspace must be explicitly rejected
  const nonGitDir = fs.mkdtempSync(path.join(ctx.tmpRoot, "ws-R15-nongit-"));
  const model = (await g.client.command("get_config")).defaultModel;
  const convNonGit = (await newConversation(g, "r15 non-git check", model)).id;
  await g.client.command("bind_workspace", { conversationId: convNonGit, workspaceRoot: nonGitDir });
  let nonGitRejected = false;
  try {
    await g.client.command("start_prompt_fanout", {
      conversationId: convNonGit,
      prompt: "[[R15A_NONGIT]] edit file",
      targets: [model, model],
    });
  } catch (err) {
    nonGitRejected = String(err?.message ?? err).toLowerCase().includes("git");
  }

  // 2. Real Git repo with 3 agents editing the SAME file concurrently
  const ws = makeWorkspace(ctx.tmpRoot, "ws-R15a", {
    "shared.txt": "line1\nvalue=baseline\nline3\n",
  });
  const conv = (await newConversation(g, "r15 parallel comparison", model)).id;
  await bindWorkspace(g, conv, ws, "collaborate");

  let nextWorker = 0;
  g.gateway.on("R15A_EDIT", (rec) => {
    const outputs = rec.toolMessages ?? [];
    const toolCount = outputs.length;
    // Each stream has a distinct tool call ID, which the real model client must echo on its next turn.
    const worker = toolCount === 0 ? `worker-${++nextWorker}` : /^call_(worker-\d+)_read$/.exec(outputs[0].id ?? "")?.[1];
    if (!worker) return { status: 400, jsonBody: { error: { message: "Missing original read call_id" } } };
    if (toolCount === 0) {
      return {
        firstByteDelayMs: 80,
        chunks: [`[${worker}] reading shared.txt`],
        toolCalls: [
          {
            id: `call_${worker}_read`,
            name: "workspace_read_file",
            arguments: JSON.stringify({ path: "shared.txt" }),
          },
        ],
      };
    }
    if (toolCount === 1) {
      return {
        firstByteDelayMs: 80,
        chunks: [`[${worker}] editing shared.txt`],
        toolCalls: [
          {
            id: `call_${worker}_edit`,
            name: "workspace_edit_file",
            arguments: JSON.stringify({
              path: "shared.txt",
              old_string: "value=baseline",
              new_string: `value=from-${worker}`,
            }),
          },
        ],
      };
    }
    if (toolCount === 2 && worker === "worker-1") {
      return {
        chunks: [`[${worker}] verifying shared.txt`],
        toolCalls: [
          {
            id: `call_${worker}_verify`,
            name: "workspace_terminal_exec",
            arguments: JSON.stringify({ command: "test -f shared.txt" }),
          },
        ],
      };
    }
    return {
      chunks: [`Done updating shared.txt for ${worker}.`],
    };
  });

  const headBefore = git(ws, ["rev-parse", "HEAD"]).trim();
  const session = await startFanoutWithCollaborateApprovals(
    g,
    conv,
    "[[R15A_EDIT]] Update value=baseline in shared.txt",
    [model, model, model],
  );
  const headAfterFanout = git(ws, ["rev-parse", "HEAD"]).trim();
  const mainBeforeMerge = fs.readFileSync(path.join(ws, "shared.txt"), "utf8");

  const firstWave = g.gateway.byTag("R15A_EDIT").filter((rec) => rec.toolMessages?.length === 0);
  const overlap = firstWave.some((a) => firstWave.some((b) => a !== b && a.tArrive < b.tEnd && b.tArrive < a.tEnd));
  const terraResponses = g.gateway.byTag("R15A_EDIT").every((rec) => rec.model === model && rec.path === "/v1/responses");
  const markers = session.branches.map((branch) => /^\+value=from-(worker-\d+)$/m.exec(branch.diff ?? "")?.[1]);
  const isolatedOk = session.status === "completed" && session.branches.length === 3 &&
    firstWave.length === 3 && overlap && terraResponses && new Set(markers).size === 3 &&
    headBefore === headAfterFanout && mainBeforeMerge.includes("value=baseline") &&
    session.branches.every((branch, i) => markers[i] && branch.modelId === model && branch.status === "completed" &&
      branch.changedFiles.includes("shared.txt") && branch.verificationStatus === (markers[i] === "worker-1" ? "passed" : "unverified"));

  // 3. Test conflict detection without overwriting main workspace, then DiscardFanout cleanup
  fs.writeFileSync(path.join(ws, "shared.txt"), "line1\nvalue=main-conflict\nline3\n", "utf8");
  git(ws, ["add", "shared.txt"]);
  git(ws, ["commit", "-m", "main diverged before merge"]);

  const conflictView = await g.client.command("merge_fanout_branch", {
    sessionId: session.sessionId,
    branchId: session.branches[0].branchId,
  });
  const mainAfterConflict = fs.readFileSync(path.join(ws, "shared.txt"), "utf8");
  const conflictOk =
    conflictView?.status === "conflict" &&
    Boolean(conflictView?.preMergeCheckpointId) &&
    conflictView?.mergeOutcome?.status === "conflict" &&
    Array.isArray(conflictView?.mergeOutcome?.files) &&
    conflictView.mergeOutcome.files.includes("shared.txt") &&
    mainAfterConflict.includes("value=main-conflict") &&
    !mainAfterConflict.includes("<<<<<<<");

  const discarded = await g.client.command("discard_fanout", {
    sessionId: session.sessionId,
  });
  const discardLeftoverWts = listFanoutWorktrees(ws);
  const discardLeftoverBranches = listFanoutBranches(ws);
  const discardDirsExist = session.branches.some((b) => fs.existsSync(b.worktreePath));
  const discardOk =
    discarded?.status === "discarded" &&
    discardLeftoverWts.length === 0 &&
    discardLeftoverBranches.length === 0 &&
    !discardDirsExist;

  // 4. Clean merge session (2 models) -> pre-merge safety checkpoint + merged + 0 leftovers
  const wsClean = makeWorkspace(ctx.tmpRoot, "ws-R15a-clean", {
    "shared.txt": "line1\nvalue=baseline\nline3\n",
  });
  const convClean = (await newConversation(g, "r15 clean merge", model)).id;
  await bindWorkspace(g, convClean, wsClean, "collaborate");

  const cleanSession = await startFanoutWithCollaborateApprovals(
    g,
    convClean,
    "[[R15A_EDIT]] Update value=baseline in shared.txt",
    [model, model],
  );
  const chosenValue = /^\+value=(from-worker-\d+)$/m.exec(cleanSession.branches[1].diff ?? "")?.[1];
  const mergedView = await g.client.command("merge_fanout_branch", {
    sessionId: cleanSession.sessionId,
    branchId: cleanSession.branches[1].branchId,
  });
  const mergedContent = fs.readFileSync(path.join(wsClean, "shared.txt"), "utf8");
  const mergeLeftoverWts = listFanoutWorktrees(wsClean);
  const mergeLeftoverBranches = listFanoutBranches(wsClean);
  const mergeDirsExist = cleanSession.branches.some((b) => fs.existsSync(b.worktreePath));
  const mergeOk =
    mergedView?.status === "merged" &&
    Boolean(mergedView?.preMergeCheckpointId) &&
    mergedView?.mergeOutcome?.status === "merged" &&
    Boolean(chosenValue) && mergedContent.includes(`value=${chosenValue}`) &&
    mergeLeftoverWts.length === 0 &&
    mergeLeftoverBranches.length === 0 &&
    !mergeDirsExist;

  out.R15a = {
    nonGitRejected,
    terraResponses,
    overlap,
    markers,
    isolatedOk,
    conflictOk,
    discardOk,
    mergeOk,
    discardLeftoverWts,
    discardLeftoverBranches,
    mergeLeftoverWts,
    mergeLeftoverBranches,
    conflictOutcome: conflictView?.mergeOutcome ?? null,
    mergedOutcome: mergedView?.mergeOutcome ?? null,
  };

  const ok = nonGitRejected && isolatedOk && conflictOk && discardOk && mergeOk;
  card.check(
    "R15a",
    "R15 Prompt Fanout parallel worktree isolation, pre-merge checkpoint, conflict reporting & 100% cleanup",
    "must",
    "non-git rejected; 3 terra agents overlap and edit same file without interference; conflict returned verbatim without overwrite; 0 leftover worktrees/branches after merge & discard",
    ok,
    `nonGit=${nonGitRejected} isolated=${isolatedOk} conflict=${conflictOk} discard=${discardOk} merge=${mergeOk}`,
  );
}

export async function runR15Fanout(ctx) {
  const { card, raw } = ctx;
  const out = (raw.R15_FANOUT = {});
  let g = null;
  try {
    g = await startGroup(ctx, "R15Fanout");
    g.gateway.state.captureText = true;
    try {
      await checkR15aPromptFanout(ctx, g, card, out);
    } catch (err) {
      out.R15a_error = String(err?.stack ?? err);
      if (!card.has("R15a")) {
        card.check(
          "R15a",
          "R15 Prompt Fanout parallel worktree isolation, merge & cleanup",
          "must",
          "see docs/benchmark.md@34ff896",
          false,
          `aborted: ${String(err?.message ?? err).slice(0, 160)}`,
        );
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
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-r15-fanout-"));
  const card = new Scorecard();
  const raw = {};
  const ctx = { repo, binary, distDir, tmpRoot, card, raw, opts: {}, appendix: [], profile: "debug" };
  try {
    await runR15Fanout(ctx);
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
