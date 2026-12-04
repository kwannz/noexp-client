// 职责：验证网关失败（HTTP 401）与乱序响应竞态后前端 `runStore` 在 <= 1s 内恢复可发送态（B12）。
// 边界与依赖：归属 `bench/scenarios`，驱动真实生产 `httpShell.ts` + `runStore.ts` 与回环服务端验证。
// 核心不变量/约束：终态事件先于 `send_message` 响应返回时，绝不可将已终结运行回退为流式锁定态。
import path from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";
import { performance } from "node:perf_hooks";
import { startGroup, newConversation } from "../lib/group.mjs";
import { sleep } from "../lib/client.mjs";
import { fmtMs } from "../lib/scorecard.mjs";

export async function runUiRecovery(ctx) {
  let group;
  const unlisten = [];
  const evidence = {};
  ctx.raw.B12 = evidence;
  try {
    const outDir = path.join(ctx.tmpRoot, "frontend-runstore");
    await build({
      configFile: false,
      logLevel: "silent",
      resolve: {
        alias: { "@": path.join(ctx.repo, "src") },
      },
      ssr: { noExternal: true },
      build: {
        outDir,
        emptyOutDir: true,
        ssr: true,
        rollupOptions: {
          input: {
            transport: path.join(ctx.repo, "src/core/transport/httpShell.ts"),
            runStore: path.join(ctx.repo, "src/core/runStore.ts"),
          },
          output: { format: "es", entryFileNames: "[name].mjs" },
        },
      },
    });
    const { createHttpShellClient } = await import(
      pathToFileURL(path.join(outDir, "transport.mjs"))
    );
    const { useRunStore } = await import(
      pathToFileURL(path.join(outDir, "runStore.mjs"))
    );
    useRunStore.getState().resetAll();

    group = await startGroup(ctx, "B12");
    const client = createHttpShellClient({
      baseUrl: group.client.origin,
      getLocationHref: () => group.client.origin,
      useGlobalBus: false,
      fetchImpl: (url, options) => {
        const headers = new Headers(options.headers);
        headers.set("cookie", group.client.cookie);
        headers.set("origin", group.client.origin);
        return fetch(url, { ...options, headers });
      },
    });

    unlisten.push(
      await client.listen("run:phase", (ev) => {
        useRunStore.getState().onPhaseEvent(ev);
      }),
    );
    unlisten.push(
      await client.listen("run:error", (ev) => {
        useRunStore.getState().onErrorEvent(ev);
      }),
    );
    unlisten.push(
      await client.listen("run:done", (ev) => {
        useRunStore.getState().onDoneEvent(ev);
      }),
    );
    for (const event of ["run:delta", "run:reasoning", "run:usage"]) {
      unlisten.push(await client.listen(event, (ev) => useRunStore.getState().onStreamEvent(ev)));
    }
    await client.ensureSession();

    // Warm the pi sidecar pool once so B12a measures failure -> UI sendable recovery rather than cold Node boot.
    const warmConv = await newConversation(group, "ui recovery warmup");
    group.gateway.on("B12_WARM", { chunks: ["warm"] });
    const warmSent = await group.client.send(warmConv.id, "[[B12_WARM]] warmup");
    await group.client.waitTerminal(warmSent.started.runId, 15_000);

    // Case 1: Gateway returns HTTP 401 -> UI must become sendable within <= 1000 ms.
    group.gateway.on("B12a", {
      status: 401,
      jsonBody: {
        error: {
          message: "Incorrect API key provided: b12",
          type: "invalid_request_error",
          code: "invalid_api_key",
        },
      },
    });
    const conv = await newConversation(group, "ui recovery 1s");
    const t0 = performance.now();
    const sent = await group.client.send(conv.id, "[[B12a]] fail with 401");
    useRunStore.getState().onSendResponse({
      runId: sent.started.runId,
      conversationId: conv.id,
      assistantMessageId: sent.started.assistantMessageId,
    });
    const deadline = performance.now() + 2000;
    while (
      useRunStore.getState().isConversationStreaming(conv.id) &&
      performance.now() < deadline
    ) {
      await sleep(5);
    }
    const recoveryMs = performance.now() - t0;
    const sendableAfterFail = !useRunStore.getState().isConversationStreaming(conv.id);

    // Case 2: Simulate late send_message response arriving AFTER terminal event (fast-fail race).
    group.gateway.on("B12b", {
      status: 401,
      jsonBody: {
        error: {
          message: "Incorrect API key provided: b12-race",
          type: "invalid_request_error",
          code: "invalid_api_key",
        },
      },
    });
    const sentRace = await group.client.send(conv.id, "[[B12b]] race ordering");
    await group.client.waitTerminal(sentRace.started.runId, 2000);
    await sleep(50);
    // Late send_message response arrives AFTER terminal event was already processed:
    useRunStore.getState().onSendResponse({
      runId: sentRace.started.runId,
      conversationId: conv.id,
      assistantMessageId: sentRace.started.assistantMessageId,
    });
    const sendableAfterLateResponse = !useRunStore
      .getState()
      .isConversationStreaming(conv.id);

    evidence.recoveryMs = recoveryMs;
    evidence.sendableAfterFail = sendableAfterFail;
    evidence.sendableAfterLateResponse = sendableAfterLateResponse;
    evidence.runState = useRunStore.getState().runs[sent.started.runId] ?? null;

    const passed =
      sendableAfterFail &&
      recoveryMs <= 1000 &&
      sendableAfterLateResponse;
    ctx.card.check(
      "B12",
      "Send button becomes available within 1 s after run failure",
      "must",
      "<= 1 s to sendable state; late send response never reverts terminal run to streaming",
      passed,
      `recovered in ${fmtMs(recoveryMs)}, sendableAfterFail=${sendableAfterFail}, lateResponseSafe=${sendableAfterLateResponse}`,
      "Built and ran production httpShell.ts + runStore.ts against real server on HTTP 401 failure and late-response race.",
    );
  } catch (error) {
    evidence.error = String(error);
    ctx.card.check(
      "B12",
      "Send button becomes available within 1 s after run failure",
      "must",
      "<= 1 s to sendable state; late send response never reverts terminal run to streaming",
      false,
      `error: ${evidence.error.slice(0, 180)}`,
      "Failed to build or run production runStore.ts against real server.",
    );
  } finally {
    for (const stop of unlisten) stop();
    if (group) await group.stop();
  }
}
