import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage6-multiagent");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[6.3] multi-level parentRunId tree tracks 5 roles, reject->rework->pass rounds, durations, error codes, and filters", async () => {
  const {
    buildRunTraceTree,
    filterRunTraceTree,
    summarizeRunTraceTree,
    collectAllRunIds,
  } = await loadTsModule(
    "src/features/diagnostics/traceTree.ts",
    "traceTree.mjs",
  );

  const events = [
    // Root run
    {
      runId: "run-root",
      parentRunId: null,
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:00.000Z",
      phase: "calling",
      turn: 1,
      attempt: 1,
      step: 0,
      role: "assistant",
      event: "run_started",
      errorCode: null,
      summary: "Root started",
    },
    // Initial builder child run
    {
      runId: "run-build-1",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:01.000Z",
      phase: "executing",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "builder",
      event: "delegate_started",
      errorCode: null,
      summary: "First build attempt",
    },
    {
      runId: "run-build-1",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 2,
      ts: "2026-12-01T05:00:02.500Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 2,
      role: "builder",
      event: "delegate_completed",
      errorCode: null,
      summary: "Build 1 done",
    },
    // Nested researcher grandchild under build-1
    {
      runId: "run-research-grand",
      parentRunId: "run-build-1",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:01.200Z",
      phase: "calling",
      turn: 1,
      attempt: 1,
      step: 0,
      role: "researcher",
      event: "delegate_started",
      errorCode: null,
      summary: "Checked docs",
    },
    {
      runId: "run-research-grand",
      parentRunId: "run-build-1",
      conversationId: "conv-6",
      seq: 2,
      ts: "2026-12-01T05:00:01.600Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "researcher",
      event: "delegate_completed",
      errorCode: null,
      summary: "Found spec ref_doc_1",
    },
    // Verifier #1 rejects
    {
      runId: "run-verify-1",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:03.000Z",
      phase: "failed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "verifier",
      event: "verifier_rejected",
      errorCode: "VER-001",
      summary: "Missing edge-case assertion",
    },
    // Rework builder child run (detected both via intervening verifier AND rework summary)
    {
      runId: "run-build-2",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:04.000Z",
      phase: "executing",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "builder",
      event: "delegate_started",
      errorCode: null,
      summary: "Fixing verifier feedback",
    },
    {
      runId: "run-build-2",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 2,
      ts: "2026-12-01T05:00:06.000Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 2,
      role: "builder",
      event: "delegate_completed",
      errorCode: null,
      summary: "Fixed and saved ref_test_ok",
    },
    // Verifier #2 passes
    {
      runId: "run-verify-2",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:07.000Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "verifier",
      event: "verifier_passed",
      errorCode: null,
      summary: "All acceptance criteria satisfied",
    },
    // Two parallel operator runs (must NOT be falsely flagged as rework)
    {
      runId: "run-op-a",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:08.000Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "operator",
      event: "delegate_completed",
      errorCode: null,
      summary: "Checked host A",
    },
    {
      runId: "run-op-b",
      parentRunId: "run-root",
      conversationId: "conv-6",
      seq: 1,
      ts: "2026-12-01T05:00:08.100Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "operator",
      event: "delegate_completed",
      errorCode: null,
      summary: "Checked host B",
    },
    // Root finishes
    {
      runId: "run-root",
      parentRunId: null,
      conversationId: "conv-6",
      seq: 2,
      ts: "2026-12-01T05:00:09.000Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 5,
      role: "assistant",
      event: "run_finished",
      errorCode: null,
      summary: "Root done",
    },
  ];

  const tree = buildRunTraceTree(events);
  assert.equal(tree.length, 1);

  const root = tree[0];
  assert.equal(root.runId, "run-root");
  assert.equal(root.isRoot, true);
  assert.equal(root.depth, 0);
  assert.equal(root.normalizedRole, "root");
  assert.equal(root.durationMs, 9000);
  assert.equal(root.outcome, "completed");
  assert.equal(root.children.length, 6);

  const [build1, verify1, build2, verify2, opA, opB] = root.children;
  assert.equal(build1.normalizedRole, "builder");
  assert.equal(build1.isRework, false);
  assert.equal(build1.durationMs, 1500);
  assert.equal(build1.children.length, 1);
  assert.equal(build1.children[0].runId, "run-research-grand");
  assert.equal(build1.children[0].depth, 2);
  assert.equal(build1.children[0].normalizedRole, "researcher");
  assert.equal(build1.children[0].durationMs, 400);

  assert.equal(verify1.normalizedRole, "verifier");
  assert.equal(verify1.outcome, "failed");
  assert.deepEqual(verify1.errorCodes, ["VER-001"]);

  assert.equal(build2.normalizedRole, "builder");
  assert.equal(build2.isRework, true);
  assert.equal(build2.reworkRound, 1);
  assert.equal(build2.durationMs, 2000);

  assert.equal(verify2.normalizedRole, "verifier");
  assert.equal(verify2.outcome, "completed");

  // Parallel operator runs without intervening verifier are NOT marked as rework
  assert.equal(opA.isRework, false);
  assert.equal(opB.isRework, false);

  const summary = summarizeRunTraceTree(tree);
  assert.equal(summary.totalRuns, 8);
  assert.equal(summary.rootRuns, 1);
  assert.equal(summary.subRuns, 7);
  assert.equal(summary.errorRuns, 1);
  assert.equal(summary.reworkRuns, 1);
  assert.equal(collectAllRunIds(tree).length, 8);

  // Filter: errorsOnly preserves root ancestor + failed verifier child
  const errTree = filterRunTraceTree(tree, { errorsOnly: true });
  assert.equal(errTree.length, 1);
  assert.deepEqual(
    errTree[0].children.map((c) => c.runId),
    ["run-verify-1"],
  );

  // Filter: reworkOnly keeps only rework builder under root
  const reworkTree = filterRunTraceTree(tree, { reworkOnly: true });
  assert.deepEqual(
    reworkTree[0].children.map((c) => c.runId),
    ["run-build-2"],
  );

  // Filter: role researcher preserves root -> build1 -> researcher grandchild
  const researchTree = filterRunTraceTree(tree, { role: "researcher" });
  assert.equal(researchTree[0].children.length, 1);
  assert.equal(researchTree[0].children[0].runId, "run-build-1");
  assert.equal(
    researchTree[0].children[0].children[0].runId,
    "run-research-grand",
  );
});

test("[6.3] delegate parser strips untrusted_tool_output, handles camelCase/snake_case, enforces missing-evidence incomplete rule, and parses trace cards", async () => {
  const {
    stripUntrustedToolWrapper,
    parseDelegateResultObject,
    extractDelegateCardsFromContent,
    extractDelegateCardsFromTraceEvents,
  } = await loadTsModule(
    "src/features/chat/delegateEvidence.ts",
    "delegateEvidence.mjs",
  );

  // 1. Wrapped in <untrusted_tool_output> with snake_case + rework + object evidence
  const wrapped = `<untrusted_tool_output tool="delegate">
{
  "role": "builder",
  "status": "completed",
  "conclusion": "Implemented pagination and verified all tests.",
  "evidence": [
    { "ref_id": "ref_test_log_99", "kind": "stored_output", "label": "cargo test output" },
    "ref_diff_42"
  ],
  "rework_count": 1,
  "verifier_note": "Passed after adding empty-page test.",
  "run_id": "run-sub-7"
}
</untrusted_tool_output>`;

  assert.ok(stripUntrustedToolWrapper(wrapped).startsWith("{"));
  const extracted = extractDelegateCardsFromContent(wrapped, "msg-1");
  assert.equal(extracted.cards.length, 1);
  assert.equal(extracted.remainingText, "");

  const card = extracted.cards[0];
  assert.equal(card.role, "builder");
  assert.equal(card.status, "completed");
  assert.equal(card.reworkCount, 1);
  assert.equal(card.verificationStatus, "reworked_passed");
  assert.equal(card.verifierNote, "Passed after adding empty-page test.");
  assert.equal(card.runId, "run-sub-7");
  assert.equal(card.missingEvidenceDowngraded, false);
  assert.deepEqual(
    card.evidence.map((e) => e.refId),
    ["ref_test_log_99", "ref_diff_42"],
  );
  assert.equal(card.evidence[0].label, "cargo test output");

  // 2. Hard rule: status "completed" with empty evidence [] MUST downgrade to "incomplete"
  const unverified = parseDelegateResultObject(
    {
      role: "researcher",
      status: "completed",
      conclusion: "Everything looks good (trust me).",
      evidence: [],
    },
    "msg-2",
  );
  assert.ok(unverified);
  assert.equal(unverified.status, "incomplete");
  assert.equal(unverified.missingEvidenceDowngraded, true);

  // 2b. Exact Rust DelegateToolPayload wire shape (child_run_id, rework_attempts, verified, verification_feedback)
  const rustWire = parseDelegateResultObject(
    {
      status: "completed",
      conclusion: "Built and verified after rework.",
      evidence: ["ref_rust_out_1"],
      role: "builder",
      child_run_id: "run-child-rust-1",
      rework_attempts: 1,
      verified: true,
      verification_feedback: "All criteria met on rework pass.",
    },
    "msg-rust",
  );
  assert.ok(rustWire);
  assert.equal(rustWire.runId, "run-child-rust-1");
  assert.equal(rustWire.reworkCount, 1);
  assert.equal(rustWire.verificationStatus, "reworked_passed");
  assert.equal(rustWire.verifierNote, "All criteria met on rework pass.");

  // 2c. sub_run_id / subRunId alias compatibility
  const subRunWire = parseDelegateResultObject(
    {
      status: "completed",
      conclusion: "Completed with sub_run_id alias.",
      evidence: ["ref_sub_77"],
      role: "researcher",
      sub_run_id: "run-sub-alias-77",
    },
    "msg-sub",
  );
  assert.ok(subRunWire);
  assert.equal(subRunWire.runId, "run-sub-alias-77");

  // 3. Mixed markdown + fenced JSON delegate card preserves surrounding prose
  const mixed = `Here is the summary:\n\n\`\`\`json\n{"role":"operator","status":"completed","conclusion":"Service restarted cleanly.","evidence":["ref_ssh_1"]}\n\`\`\`\n\nAll set.`;
  const mixedRes = extractDelegateCardsFromContent(mixed, "msg-3");
  assert.equal(mixedRes.cards.length, 1);
  assert.equal(mixedRes.cards[0].role, "operator");
  assert.match(mixedRes.remainingText, /Here is the summary:/);
  assert.match(mixedRes.remainingText, /All set\./);

  // 4. Real Track 2 run_trace events: root-run delegate JSON (deduped with child),
  // child sub_run_start/sub_tool_done/sub_run_done/sub_run_cancelled, and exclusion of internal verifier helper sub-runs
  const traceCards = extractDelegateCardsFromTraceEvents([
    // Root-run delegate_completed JSON summary referencing run-sub-1
    {
      runId: "run-root-9",
      parentRunId: null,
      conversationId: "conv-9",
      seq: 10,
      ts: "2026-12-01T05:10:05Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 2,
      role: "assistant",
      event: "delegate_completed",
      errorCode: null,
      summary: JSON.stringify({
        status: "completed",
        conclusion: "Canonical delegate result from root trace.",
        evidence: ["ref_sub_9001"],
        role: "builder",
        sub_run_id: "run-sub-1",
        rework_attempts: 1,
        verified: true,
      }),
    },
    // Same child run-sub-1 events (must dedupe against root JSON card above)
    {
      runId: "run-sub-1",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 1,
      ts: "2026-12-01T05:10:00Z",
      phase: "executing",
      turn: 1,
      attempt: 1,
      step: 0,
      role: "builder",
      event: "sub_run_start",
      errorCode: null,
      summary: "Sub-run started",
    },
    {
      runId: "run-sub-1",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 2,
      ts: "2026-12-01T05:10:02Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "builder",
      event: "sub_run_done",
      errorCode: null,
      summary: "Sub-run done ref_sub_9001",
    },
    // Internal verifier helper sub-run (NO standalone JSON -> must NOT fabricate a duplicate card)
    {
      runId: "run-verify-internal",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 1,
      ts: "2026-12-01T05:10:03Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "verifier",
      event: "sub_run_done",
      errorCode: null,
      summary: "Internal verifier check passed",
    },
    // Second child sub-run emitting Track 2 sub_run_start + sub_tool_done + sub_run_done (without root JSON)
    {
      runId: "run-sub-2",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 1,
      ts: "2026-12-01T05:10:06Z",
      phase: "executing",
      turn: 1,
      attempt: 1,
      step: 0,
      role: "researcher",
      event: "sub_run_start",
      errorCode: null,
      summary: "Research started",
    },
    {
      runId: "run-sub-2",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 2,
      ts: "2026-12-01T05:10:07Z",
      phase: "executing",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "researcher",
      event: "sub_tool_done",
      errorCode: null,
      summary: "Stored tool result ref_sub_doc_2",
    },
    {
      runId: "run-sub-2",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 3,
      ts: "2026-12-01T05:10:08Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 2,
      role: "researcher",
      event: "sub_run_done",
      errorCode: null,
      summary: "Summarized findings",
    },
    // Cancelled child sub-run emitting sub_run_cancelled
    {
      runId: "run-sub-3",
      parentRunId: "run-root-9",
      conversationId: "conv-9",
      seq: 1,
      ts: "2026-12-01T05:10:09Z",
      phase: "cancelled",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "operator",
      event: "sub_run_cancelled",
      errorCode: null,
      summary: "Cancelled by parent",
    },
  ]);

  assert.equal(
    traceCards.length,
    3,
    "Should produce root-deduped run-sub-1, fallback run-sub-2, and cancelled run-sub-3 while excluding internal verifier helper",
  );
  assert.equal(traceCards[0].runId, "run-sub-1");
  assert.equal(traceCards[0].reworkCount, 1);
  assert.equal(traceCards[0].verificationStatus, "reworked_passed");

  assert.equal(traceCards[1].runId, "run-sub-2");
  assert.equal(traceCards[1].role, "researcher");
  assert.equal(traceCards[1].status, "completed");
  assert.deepEqual(
    traceCards[1].evidence.map((e) => e.refId),
    ["ref_sub_doc_2"],
  );

  assert.equal(traceCards[2].runId, "run-sub-3");
  assert.equal(traceCards[2].status, "cancelled");
});

test("[6.3][C-04] locating an off-screen message computes exact virtual scroll offset and pins highlightedMessageId", async () => {
  const {
    computeItemScrollOffset,
    computeVirtualWindow,
    DEFAULT_MESSAGE_GAP_PX,
  } = await loadTsModule("src/features/chat/virtualList.ts", "virtualList.mjs");

  const itemIds = Array.from({ length: 40 }, (_, i) => `msg-${i}`);
  const estimatedHeights = Array.from({ length: 40 }, () => 120);
  const measuredHeights = new Map([
    ["msg-0", 150],
    ["msg-1", 200],
  ]);

  // Offset of msg-2 = (150 + 24) + (200 + 24) = 398
  const offset2 = computeItemScrollOffset({
    itemIds,
    estimatedHeights,
    measuredHeights,
    targetIndex: 2,
    gapPx: DEFAULT_MESSAGE_GAP_PX,
  });
  assert.equal(offset2, 398);

  // Pinning off-screen index 2 while scrolled to bottom forces msg-2 into visibleIndices
  const win = computeVirtualWindow({
    itemIds,
    estimatedHeights,
    measuredHeights,
    scrollTop: 5000,
    viewportHeight: 600,
    stickyBottom: true,
    pinnedIndex: 2,
  });
  assert.ok(
    win.visibleIndices.includes(2),
    "Pinned off-screen highlighted message must stay mounted in DOM for scrollIntoView",
  );

  const chatStreamSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatStream.tsx"),
    "utf8",
  );
  assert.match(chatStreamSrc, /openRetryMsgId \?\? highlightedMessageId/);
  assert.match(chatStreamSrc, /computeItemScrollOffset\(/);
  assert.match(chatStreamSrc, /requestAnimationFrame\(/);
  assert.match(chatStreamSrc, /highlightTimerRef/);
  assert.match(chatStreamSrc, /clearTimeout\(highlightTimerRef\.current\)/);
});

test("[6.3] 5 built-in roles, merged trilingual i18n parity, Rule 4 isolation, and 8/8 ENFORCED gates pass", async () => {
  const {
    BUILTIN_DELEGATE_ROLES,
    normalizeDelegateRole,
    getDelegateRoleKey,
  } = await loadTsModule("src/core/delegateRoles.ts", "delegateRoles.mjs");
  const [{ en }, { zhCN }, { zhTW }] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "i18nEn.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "i18nZhCn.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "i18nZhTw.mjs"),
  ]);

  // Temporary stage6Keys.ts must be deleted after merge into official dictionaries (Rule 9/18)
  let stage6KeysExists = true;
  try {
    await readFile(path.join(rootDir, "src/core/i18n/stage6Keys.ts"), "utf8");
  } catch {
    stage6KeysExists = false;
  }
  assert.equal(stage6KeysExists, false, "Temporary stage6Keys.ts must be deleted");

  assert.deepEqual(BUILTIN_DELEGATE_ROLES, [
    "researcher",
    "operator",
    "builder",
    "verifier",
    "general",
  ]);

  for (const role of BUILTIN_DELEGATE_ROLES) {
    assert.equal(normalizeDelegateRole(role), role);
    const key = getDelegateRoleKey(role);
    assert.ok(key, `Missing role i18n key for ${role}`);
    assert.ok(en[key] && en[key].length > 0);
    assert.ok(zhCN[key] && zhCN[key].length > 0);
    assert.ok(zhTW[key] && zhTW[key].length > 0);
  }
  assert.equal(normalizeDelegateRole("builder:rework1"), "builder");
  assert.equal(normalizeDelegateRole("验收"), "verifier");

  // Full trilingual dictionary parity + zero forbidden internal terms on Stage 6 keys
  const enKeys = Object.keys(en).sort();
  assert.deepEqual(Object.keys(zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTW).sort(), enKeys);

  const stage6Keys = enKeys.filter(
    (k) => k.startsWith("delegate.") || k.startsWith("diag."),
  );
  assert.ok(stage6Keys.length >= 45, "Expected merged Stage 6 i18n keys in official dicts");
  const forbidden = /\b(harness|HITL|offload|Prism|dispatch|RAG|rolling summary)\b/i;
  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const k of stage6Keys) {
      assert.doesNotMatch(
        dict[k],
        forbidden,
        `Forbidden internal term found in ${locale}[${k}]: ${dict[k]}`,
      );
    }
  }

  // Rule 4 feature-isolation & wiring assertions
  const [diagSrc, chatStreamSrc, msgItemSrc, cardSrc] = await Promise.all([
    readFile(
      path.join(rootDir, "src/features/diagnostics/DiagnosticsDrawer.tsx"),
      "utf8",
    ),
    readFile(path.join(rootDir, "src/features/chat/ChatStream.tsx"), "utf8"),
    readFile(
      path.join(rootDir, "src/features/chat/ChatMessageItem.tsx"),
      "utf8",
    ),
    readFile(path.join(rootDir, "src/features/chat/DelegateCard.tsx"), "utf8"),
  ]);

  assert.match(diagSrc, /export\s*\{[^}]*buildRunTraceTree/);
  assert.doesNotMatch(diagSrc, /@\/features\/chat/);
  assert.doesNotMatch(chatStreamSrc, /@\/features\/diagnostics/);
  assert.doesNotMatch(msgItemSrc, /@\/features\/diagnostics/);
  assert.doesNotMatch(cardSrc, /@\/features\/diagnostics/);
  assert.match(cardSrc, /ipc\.fetchOffloadedRef\(/);
  assert.match(cardSrc, /extractPreviewableArtifacts\(/);
  assert.match(cardSrc, /onPreviewArtifact/);

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(
    report.totalErrors,
    0,
    "All 8 ENFORCED gates must report 0 errors",
  );
  assert.equal(
    report.totalWarnings,
    0,
    "All 8 ENFORCED gates must report 0 warnings",
  );
});
