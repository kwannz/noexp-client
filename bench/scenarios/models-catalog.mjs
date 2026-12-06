// M1 · Live NOEXP directory: every text model offered, image models not, only synced models
// selectable, metadata refresh, and unavailable states (GW-MODELS).
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { connect, pointAtGateway } from "../lib/client.mjs";
import { LIVE_IMAGE_MODELS, LIVE_TEXT_MODELS, PUBLISHED_GPT6_CONTEXT_WINDOW, createGateway, directoryEntry } from "../lib/gateway.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

export async function runModelsCatalog(ctx) {
  const { card, raw } = ctx;
  const out = (raw.M = {});
  const title = "Every live NOEXP text and image model is offered and only synced models can be chosen";
  const threshold = "7 text models + 3 image models, live names, unsynced/unlisted choices refused, explicit errors on unavailable catalog";
  let gateway, server, client;
  try {
    const dataDir = path.join(ctx.tmpRoot, "data-M");
    gateway = await createGateway();
    let directory = { data: [] };
    gateway.on("__models__", (request) => request.headers.authorization
      ? { jsonBody: directory }
      : { status: 401, rawBody: "Authentication required" });
    server = await startServer({ binary: ctx.binary, dataDir, distDir: ctx.distDir, gatewayPort: gateway.port });
    client = await connect(server);
    const query = () => Promise.all(["list_models", "sync_gateway_models"].map((command) => client.commandRaw(command)));
    const [unconfiguredList, unconfiguredSync] = await query();
    const unconfigured = unconfiguredList.status === 200 && unconfiguredList.json?.length === 0 && unconfiguredSync.status >= 400;

    await pointAtGateway(client, gateway.baseUrl);
    const chooseDefault = async (model) => client.commandRaw("save_config", {
      config: { ...(await client.command("get_config")), defaultModel: model },
    });
    const createOn = (activeModel) => client.commandRaw("create_conversation", { title: "M1", activeModel });
    const refusedBeforeSync = [await chooseDefault("gpt-6-luna"), await createOn("gpt-6-luna")]
      .every(({ status, text }) => status === 400 && text.includes("MDL-001"));

    // The real directory names each model but carries no window or prices: the name follows the
    // live directory, the window is the published NOEXP figure, and no price is reported.
    const allLiveModels = [...LIVE_TEXT_MODELS, ...LIVE_IMAGE_MODELS];
    const metadata = (responses, lunaName) => responses.every(({ status, json }) =>
      status === 200 && JSON.stringify(json?.map((m) => m.id)) === JSON.stringify(allLiveModels) &&
      json[0].name === lunaName &&
      json.filter((m) => m.kind === "chat").every((m) => m.contextWindow === PUBLISHED_GPT6_CONTEXT_WINDOW &&
        m.isEstimated === false && !("inputPricePer1k" in m)) &&
      json.filter((m) => m.kind === "image").length === LIVE_IMAGE_MODELS.length);
    const live = (lunaName) => ({ object: "list", data: [
      ...LIVE_TEXT_MODELS.map((id) => directoryEntry(id, id === "gpt-6-luna" ? lunaName : id)),
      ...LIVE_IMAGE_MODELS.map((id) => directoryEntry(id)),
      ...["tts-1", "gpt-4o-mini-tts", "text-embedding-3-small"].map((id) => directoryEntry(id)),
    ] });
    directory = live("Luna first");
    const initial = metadata(await query(), "Luna first");
    directory = live("Luna renamed");
    const refreshed = metadata(await query(), "Luna renamed");

    const savedLuna = await chooseDefault("gpt-6-luna");
    const lunaDefault = savedLuna.status === 200 && savedLuna.json?.defaultModel === "gpt-6-luna";
    const inherited = await createOn(null);
    const conversationOnDefault = inherited.status === 200 && inherited.json?.activeModel === "gpt-6-luna";
    const switched = await client.commandRaw("update_conversation_model", { conversationId: inherited.json?.id, model: "gpt-6.2-astra" });
    const perConversation = switched.status === 200 && switched.json?.activeModel === "gpt-6.2-astra";
    const unsupportedRefused = [await chooseDefault("tts-1"), await createOn("text-embedding-3-small")]
      .every(({ status, text }) => status === 400 && text.includes("MDL-002"));

    directory = { object: "list", data: ["tts-1", "text-embedding-3-small"].map((id) => directoryEntry(id)) };
    const missing = (await query()).every(({ status, text }) => status >= 400 && text.includes("NET-011"));
    gateway.on("__models__", { status: 500, rawBody: "Directory unavailable" });
    const upstreamError = (await query()).every(({ status, text }) => status >= 400 && text.includes("500"));
    await gateway.close();
    gateway = null;
    const disconnected = (await query()).every(({ status }) => status >= 400);

    out.M1 = { unconfigured, refusedBeforeSync, initial, refreshed, lunaDefault, conversationOnDefault, perConversation,
      unsupportedRefused, missing, upstreamError, disconnected };
    card.check("M1", title, "scored", threshold, Object.values(out.M1).every(Boolean), JSON.stringify(out.M1));
  } catch (error) {
    out.error = String(error?.message ?? error);
    card.check("M1", title, "scored", threshold, false, out.error);
  } finally {
    client?.close();
    await server?.stop();
    await gateway?.close();
  }
}

const isMain =
  process.argv[1] &&
  path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
  const binary = serverBinary({ build: false }).path;
  const distDir = path.join(repo, "dist");
  const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-bench-m1-"));
  const card = new Scorecard();
  const raw = {};
  try {
    await runModelsCatalog({ repo, binary, distDir, tmpRoot, card, raw });
    for (const r of card.rows) {
      process.stdout.write(`${r.status.padEnd(4)} ${r.id.padEnd(4)} ${r.name} — ${r.measured}\n  ${r.detail}\n`);
    }
    const failed = card.rows.some((r) => r.status !== "PASS");
    process.exitCode = failed ? 1 : 0;
  } finally {
    killAllServers();
    fs.rmSync(tmpRoot, { recursive: true, force: true });
  }
}
