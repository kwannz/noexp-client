// 职责：为账户及 CLI 验收提供真实 OAuth/Responses 协议对端。
// 边界与依赖：仅替代无法离线运行的外部网关；保留 PKCE、令牌和 App Key 校验。
// 核心不变量：调用方真实执行 noexp 登录流程，测试结束关闭全部套接字。
import http from "node:http";
import crypto from "node:crypto";
import { BENCH_MODEL, directoryEntry } from "../../bench/lib/gateway.mjs";
import { deferCleanup } from "./cleanup.mjs";

function s256Base64Url(verifier) {
  return crypto.createHash("sha256").update(verifier).digest("base64url");
}

export async function startAccountAndModelGateway(t) {
  const state = {
    balance: 0.42,
    lowBalanceThreshold: 2.0,
    refuseWithInsufficientBalance: true,
    authorizeUrlsIssued: [],
    summaryFetches: 0,
    requests: [],
  };
  const clients = new Map();
  const codes = new Map();
  const activeAccess = new Set();
  const activeRefresh = new Map();
  let seq = 0;
  let origin = "";

  const server = http.createServer(async (req, res) => {
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const rawBody = Buffer.concat(chunks).toString("utf8");
    const url = new URL(req.url, origin);
    state.requests.push(`${req.method} ${url.pathname}`);
    const sendJson = (status, body) => {
      res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store" });
      res.end(JSON.stringify(body));
    };

    if (req.method === "GET" && url.pathname === "/.well-known/oauth-protected-resource/api/v1/client") {
      return sendJson(200, { resource: `${origin}/api/v1/client`, authorization_servers: [origin], scopes_supported: ["app"] });
    }
    if (req.method === "GET" && url.pathname === "/.well-known/oauth-authorization-server") {
      return sendJson(200, {
        issuer: origin,
        authorization_endpoint: `${origin}/oauth/mcp/authorize`,
        token_endpoint: `${origin}/api/v1/mcp/oauth/token`,
        registration_endpoint: `${origin}/api/v1/mcp/oauth/register`,
        revocation_endpoint: `${origin}/api/v1/mcp/oauth/revoke`,
        code_challenge_methods_supported: ["S256"],
        token_endpoint_auth_methods_supported: ["none"],
        scopes_supported: ["mcp"],
      });
    }
    if (req.method === "POST" && url.pathname === "/api/v1/mcp/oauth/register") {
      const data = JSON.parse(rawBody);
      const clientId = `client-${++seq}`;
      clients.set(clientId, data.redirect_uris);
      return sendJson(201, {
        client_id: clientId,
        client_name: data.client_name,
        token_endpoint_auth_method: "none",
        redirect_uris: data.redirect_uris,
        grant_types: data.grant_types,
        response_types: data.response_types,
        client_id_issued_at: 1767225600,
      });
    }
    if (req.method === "GET" && url.pathname === "/oauth/mcp/authorize") {
      const clientId = url.searchParams.get("client_id");
      const redirectUri = url.searchParams.get("redirect_uri");
      const challenge = url.searchParams.get("code_challenge");
      const oauthState = url.searchParams.get("state");
      const code = `code-${++seq}`;
      codes.set(code, { clientId, redirectUri, challenge });
      const callback = new URL(redirectUri);
      callback.searchParams.set("code", code);
      callback.searchParams.set("state", oauthState);
      res.writeHead(302, { location: callback.href, "cache-control": "no-store" });
      return res.end();
    }
    if (req.method === "POST" && url.pathname === "/api/v1/mcp/oauth/token") {
      const form = new URLSearchParams(rawBody);
      const grantType = form.get("grant_type");
      if (grantType === "refresh_token") {
        const rt = form.get("refresh_token");
        const owner = activeRefresh.get(rt);
        if (!owner) return sendJson(400, { error: "invalid_grant" });
        activeRefresh.delete(rt);
        const nextAt = `app_at_${++seq}`;
        const nextRt = `app_rt_${++seq}`;
        activeAccess.add(nextAt);
        activeRefresh.set(nextRt, owner);
        return sendJson(200, { access_token: nextAt, refresh_token: nextRt, token_type: "Bearer", expires_in: 600, scope: "app" });
      }
      const grant = codes.get(form.get("code"));
      codes.delete(form.get("code"));
      if (!grant || s256Base64Url(form.get("code_verifier") || "") !== grant.challenge) {
        return sendJson(400, { error: "invalid_grant" });
      }
      const at = `app_at_${++seq}`;
      const rt = `app_rt_${++seq}`;
      activeAccess.add(at);
      activeRefresh.set(rt, grant.clientId);
      return sendJson(200, { access_token: at, refresh_token: rt, token_type: "Bearer", expires_in: 600, scope: "app" });
    }
    if (req.method === "POST" && url.pathname === "/api/v1/client/bootstrap") {
      const body = JSON.parse(rawBody);
      return sendJson(200, {
        code: 0,
        message: "success",
        data: {
          api_key: {
            id: 1,
            key: `sk-live-gtm-${body.device_id}`,
            name: `noexp-app · ${body.device_name}`,
            source: "app",
            status: "active",
            created: true,
          },
          group: { id: 7, name: "NOEXP Standard", platform: "openai" },
          balance: state.balance,
          currency: "USD",
          low_balance_threshold: state.lowBalanceThreshold,
          beta_credit: { status: "granted", granted_now: true, amount: 0.5, granted_at: "2026-12-04T00:00:00Z" },
        },
      });
    }
    if (req.method === "GET" && url.pathname === "/api/v1/client/account") {
      state.summaryFetches += 1;
      return sendJson(200, {
        code: 0,
        message: "success",
        data: {
          balance: state.balance,
          currency: "USD",
          low_balance_threshold: state.lowBalanceThreshold,
          month: {
            start: "2026-12-01T00:00:00Z",
            end: "2027-01-01T00:00:00Z",
            timezone: "UTC",
            as_of: "2026-12-04T12:00:00Z",
            requests: 3,
            total_tokens: 1200,
            cost: 0.08,
            actual_cost: 0.08,
          },
          beta_credit: { status: "granted", amount: 0.5, granted_at: "2026-12-04T00:00:00Z" },
          app_group: { id: 7, name: "NOEXP Standard", platform: "openai" },
        },
      });
    }
    if (req.method === "GET" && url.pathname === "/v1/models") {
      return sendJson(200, { object: "list", data: [directoryEntry(BENCH_MODEL, "GPT-6.1 Terra")] });
    }
    if (req.method === "POST" && url.pathname === "/v1/responses") {
      if (state.refuseWithInsufficientBalance) {
        return sendJson(403, { code: "INSUFFICIENT_BALANCE", message: "Insufficient account balance" });
      }
      const reqBody = rawBody ? JSON.parse(rawBody) : {};
      const text = "Top-up confirmed! Ready to build locally with ego lite, cua-driver, SSH, and Git.";
      const responseId = `resp_gtm_${++seq}`;
      const messageId = `msg_gtm_${seq}`;
      const textPart = { type: "output_text", text, annotations: [] };
      const message = { type: "message", id: messageId, role: "assistant", status: "completed", content: [textPart] };
      const response = {
        object: "response", id: responseId, created_at: Math.floor(Date.now() / 1000),
        model: reqBody.model || BENCH_MODEL, status: "completed", output: [message], error: null, incomplete_details: null,
        usage: { input_tokens: 24, output_tokens: 18, total_tokens: 42 },
      };
      if (!reqBody.stream) return sendJson(200, response);
      res.writeHead(200, { "content-type": "text/event-stream; charset=utf-8", "cache-control": "no-cache" });
      let seqNo = 0;
      const write = (type, fields) => res.write(`event: ${type}\ndata: ${JSON.stringify({ type, sequence_number: seqNo++, ...fields })}\n\n`);
      const textIndex = { item_id: messageId, output_index: 0, content_index: 0 };
      write("response.created", { response: { ...response, status: "in_progress", output: [] } });
      write("response.output_item.added", { output_index: 0, item: { ...message, status: "in_progress", content: [] } });
      write("response.content_part.added", { ...textIndex, part: { ...textPart, text: "" } });
      write("response.output_text.delta", { ...textIndex, delta: text });
      write("response.output_text.done", { ...textIndex, text });
      write("response.content_part.done", { ...textIndex, part: textPart });
      write("response.output_item.done", { output_index: 0, item: message });
      write("response.completed", { response });
      return res.end();
    }
    sendJson(404, { error: "not_found" });
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = server.address().port;
  origin = `http://127.0.0.1:${port}`;
  deferCleanup(t, () => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
  return { port, origin, state };
}
