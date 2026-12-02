// M1 · Live NOEXP directory visibility, metadata refresh, and unavailable states.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { connect, pointAtGateway } from "../lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../lib/gateway.mjs";
import { Scorecard } from "../lib/scorecard.mjs";
import { killAllServers, startServer } from "../lib/server.mjs";

export async function runModelsCatalog(ctx) {
  const { card, raw } = ctx;
  const out = (raw.M = {});
  const title = "Terra metadata follows the live NOEXP directory";
  // GC-01 / ADR-011: every listed model is kept with Terra first; Terra must be present.
  const threshold = "every listed model with Terra first, live metadata, explicit errors on unavailable catalog";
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
    const metadata = (responses, contextWindow, inputPrice, others = []) => responses.every(({ status, json }) =>
      status === 200 && JSON.stringify(json?.map((model) => model.id)) === JSON.stringify([BENCH_MODEL, ...others]) &&
      json[0].contextWindow === contextWindow && json[0].inputPricePer1k === inputPrice);
    directory = { data: [{ id: "unrelated-directory-entry" }, { id: BENCH_MODEL, context_window: 8000, input_price_per_1k: 0.5 }] };
    const initial = metadata(await query(), 8000, 0.5, ["unrelated-directory-entry"]);
    directory = { data: [{ id: BENCH_MODEL, context_window: 16000 }] };
    const refreshed = metadata(await query(), 16000, null);

    directory = { data: [{ id: "unrelated-directory-entry" }] };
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
  const binary = path.join(repo, "target", "debug", process.platform === "win32" ? "server.exe" : "server");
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
