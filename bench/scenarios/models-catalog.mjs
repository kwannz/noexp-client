// M1 · Live NOEXP directory visibility, metadata refresh, and unavailable states.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { connect, pointAtGateway } from "../lib/client.mjs";
import { BENCH_MODEL, PUBLISHED_TERRA_CONTEXT_WINDOW, createGateway, directoryEntry } from "../lib/gateway.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";
import { serverBinary } from "../../scripts/lib/server-binary.mjs";

export async function runModelsCatalog(ctx) {
  const { card, raw } = ctx;
  const out = (raw.M = {});
  const title = "Terra metadata follows the live NOEXP directory";
  const threshold = "one supported model, live metadata, explicit errors on unavailable catalog";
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
    // The real directory names each model but carries no window or prices: the name follows the
    // live directory, the window is the published NOEXP figure, and prices stay unknown.
    const metadata = (responses, name) => responses.every(({ status, json }) =>
      status === 200 && json?.length === 1 && json[0].id === BENCH_MODEL && json[0].name === name &&
      json[0].contextWindow === PUBLISHED_TERRA_CONTEXT_WINDOW && json[0].isEstimated === false &&
      json[0].inputPricePer1k === null);
    directory = { object: "list", data: [directoryEntry("unrelated-directory-entry"), directoryEntry(BENCH_MODEL, "Terra first")] };
    const initial = metadata(await query(), "Terra first");
    directory = { object: "list", data: [directoryEntry(BENCH_MODEL, "Terra renamed")] };
    const refreshed = metadata(await query(), "Terra renamed");

    directory = { object: "list", data: [directoryEntry("unrelated-directory-entry")] };
    const missing = (await query()).every(({ status, text }) => status >= 400 && text.includes("NET-011"));
    gateway.on("__models__", { status: 500, rawBody: "Directory unavailable" });
    const upstreamError = (await query()).every(({ status, text }) => status >= 400 && text.includes("500"));
    await gateway.close();
    gateway = null;
    const disconnected = (await query()).every(({ status }) => status >= 400);

    out.M1 = { unconfigured, initial, refreshed, missing, upstreamError, disconnected };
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
