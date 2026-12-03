// NC-CL-09: execute the frontend transport and state reducer against a real noexp process.
// Only the external gateway is a local HTTP protocol peer. It handles discovery, registration
// and rejected consent; no SQLite, client command, callback listener or event stream is replaced.
import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { startServer } from "../bench/lib/server.mjs";
import { ShellClient } from "../bench/lib/client.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

async function gateway(t) {
  const registered = new Map();
  let malformed = true;
  let origin;
  const requests = [];
  const server = http.createServer(async (req, res) => {
    const parts = [];
    for await (const part of req) parts.push(part);
    const body = Buffer.concat(parts).toString();
    const url = new URL(req.url, origin);
    requests.push({ path: url.pathname, origin: req.headers.origin, authorization: req.headers.authorization });
    const json = (status, payload) => { res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" }); res.end(JSON.stringify(payload)); };
    if (url.pathname === "/.well-known/oauth-protected-resource/api/v1/client") {
      if (malformed) { res.writeHead(200, { "content-type": "text/html" }); res.end("<!doctype html><title>Not metadata</title>"); return; }
      json(200, { resource: `${origin}/api/v1/client`, authorization_servers: [origin], scopes_supported: ["app"] });
    } else if (url.pathname === "/.well-known/oauth-authorization-server") {
      json(200, { issuer: origin, authorization_endpoint: `${origin}/oauth/mcp/authorize`, token_endpoint: `${origin}/api/v1/mcp/oauth/token`, registration_endpoint: `${origin}/api/v1/mcp/oauth/register`, revocation_endpoint: `${origin}/api/v1/mcp/oauth/revoke`, code_challenge_methods_supported: ["S256"], scopes_supported: ["mcp"] });
    } else if (url.pathname === "/api/v1/mcp/oauth/register") {
      const data = JSON.parse(body);
      const redirect = new URL(data.redirect_uris[0]);
      if (redirect.protocol !== "http:" || redirect.hostname !== "127.0.0.1" || !redirect.port || data.token_endpoint_auth_method !== "none") {
        json(400, { error: "invalid_request" }); return;
      }
      const clientId = `registered-${registered.size + 1}`;
      registered.set(clientId, redirect.href);
      json(201, { client_id: clientId });
    } else if (url.pathname === "/oauth/mcp/authorize") {
      if (registered.get(url.searchParams.get("client_id")) !== url.searchParams.get("redirect_uri") || url.searchParams.get("scope") !== "app" || url.searchParams.get("code_challenge_method") !== "S256" || !url.searchParams.get("state")) {
        json(400, { error: "invalid_request" }); return;
      }
      const callback = new URL(url.searchParams.get("redirect_uri"));
      callback.searchParams.set("state", url.searchParams.get("state"));
      callback.searchParams.set("error", "access_denied");
      res.writeHead(302, { location: callback.href, "cache-control": "no-store" }); res.end();
    } else json(404, { error: "not_found" });
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  origin = `http://127.0.0.1:${server.address().port}`;
  deferCleanup(t, () => new Promise(resolve => { server.closeAllConnections(); server.close(resolve); }));
  return { port: server.address().port, requests, enable: () => { malformed = false; } };
}

test("[NC-CL-09] frontend account commands handle failed discovery, cancellation and rejected browser consent through real HTTP and SSE", { timeout: 120_000 }, async (t) => {
  const scratch = await mkdtemp(path.join(tmpdir(), "noexp-account-transport-"));
  deferCleanup(t, () => rm(scratch, { recursive: true, force: true }));
  await mkdir(".test-cache", { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/account-transport-"));
  deferCleanup(t, () => rm(bundleDir, { recursive: true, force: true }));
  const { createAccountTransport, createHttpShellClient, initialAccountState, reduceAccount, createTranslator, describeAppError } = await bundleHarness(bundleDir, "account-transport", [
    'export { createAccountTransport } from "@/core/transport/accountCommands";',
    'export { createHttpShellClient } from "@/core/transport/httpShell";',
    'export { initialAccountState, reduceAccount } from "@/features/settings/accountFlow";',
    'export { createTranslator } from "@/core/i18n";',
    'export { describeAppError } from "@/core/errors";',
  ]);
  const peer = await gateway(t);
  const dist = path.join(scratch, "dist");
  await mkdir(dist);
  await writeFile(path.join(dist, "index.html"), "<!doctype html><title>Account transport test</title>");
  const server = await startServer({ binary: serverBinary().path, dataDir: path.join(scratch, "data"), distDir: dist, gatewayPort: peer.port });
  deferCleanup(t, () => server.stop());
  const client = new ShellClient(server.port);
  deferCleanup(t, () => client.close());
  await client.openSession();
  await client.openEvents();
  const httpClient = createHttpShellClient({ baseUrl: client.origin, useGlobalBus: false, fetchImpl: (url, options = {}) => {
    const headers = new Headers(options.headers);
    headers.set("origin", client.origin); headers.set("cookie", client.cookie);
    return fetch(url, { ...options, headers });
  } });
  const account = createAccountTransport(command => httpClient.sendCommand(command));
  const translate = createTranslator("en");
  const callbackCopy = {
    titleOk: translate("account.callbackOkTitle"), bodyOk: translate("account.callbackOkBody"),
    titleFail: translate("account.callbackFailTitle"), bodyFail: translate("account.callbackFailBody"),
    titleDeclined: translate("account.callbackDeclinedTitle"), bodyDeclined: translate("account.callbackDeclinedBody"),
  };
  const status = await account.noexpAccountStatus();
  assert.equal(status.signedIn, false);
  assert.equal(status.hasApiKey, false);
  await assert.rejects(account.noexpSignInStart({ deviceName: "Protocol test", callbackCopy }), error => {
    assert.equal(error.code, "ACC-030");
    assert.match(describeAppError(error, translate).summary, /sign-in configuration/);
    return true;
  });
  peer.enable();
  const cancelled = await account.noexpSignInStart({ deviceName: "Protocol test", callbackCopy });
  assert.equal(cancelled.opened, false, "HTTP shell never opens a browser on the server");
  let state = reduceAccount(initialAccountState(), { type: "started", started: cancelled });
  await account.noexpSignInCancel(cancelled.loginId);
  const cancelEvent = await client.waitFor(event => event.event === "account:sign_in" && event.payload.loginId === cancelled.loginId && event.payload.phase === "cancelled", 10_000);
  assert.ok(cancelEvent, "cancel command must produce its real terminal event");
  state = reduceAccount(state, { type: "signIn", event: cancelEvent.payload });
  assert.equal(state.signIn.phase, "cancelled");
  assert.equal(state.started, null);
  const declined = await account.noexpSignInStart({ deviceName: "Protocol test", callbackCopy });
  state = reduceAccount(state, { type: "started", started: declined });
  const callback = await fetch(declined.authorizeUrl);
  assert.equal(callback.status, 200);
  assert.match(await callback.text(), /Authorization declined/);
  const declinedEvent = await client.waitFor(event => event.event === "account:sign_in" && event.payload.loginId === declined.loginId && event.payload.phase === "declined", 10_000);
  assert.ok(declinedEvent, "callback rejection must reach the real event stream");
  state = reduceAccount(state, { type: "signIn", event: declinedEvent.payload });
  assert.equal(state.signIn.phase, "declined");
  assert.equal(state.started, null);
  const after = await account.noexpAccountStatus();
  assert.equal(after.signedIn, false);
  assert.equal(after.hasApiKey, false);
  assert.equal(after.loginPending, null);
  assert.ok(peer.requests.some(request => request.path === "/oauth/mcp/authorize"));
  assert.ok(peer.requests.every(request => !request.origin && !request.authorization), "account protocol requests carry neither frontend Origin nor user credentials");
});
