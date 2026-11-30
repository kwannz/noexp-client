import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import path from "path";
import type { IncomingMessage, ServerResponse } from "http";

const MAX_PROXY_BODY_BYTES = 25 * 1024 * 1024; // 25 MB (supports multi-image vision requests)
const MAX_TARGET_URL_LENGTH = 4096;
const PROXY_HEADERS_TIMEOUT_MS = 60_000;
const PROXY_STREAM_IDLE_TIMEOUT_MS = 120_000;
const MAX_PROXY_REDIRECTS = 3;
const ALLOWED_PROXY_METHODS = new Set(["GET", "POST", "HEAD"]);
const ALLOWED_FORWARD_HEADERS = [
  "authorization",
  "content-type",
  "accept",
  "x-api-key",
  "anthropic-version",
] as const;

class ProxyHttpError extends Error {
  statusCode: number;
  constructor(statusCode: number, message: string) {
    super(message);
    this.statusCode = statusCode;
  }
}

function sanitizeHeaderValue(value: string): string {
  return value.replace(/[\r\n\0]+/g, "").trim();
}

function isBlockedTargetHost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/^\[|\]$/g, "");
  if (!host) return true;

  // Cloud instance metadata hostnames
  if (
    host === "metadata.google.internal" ||
    host === "metadata.goog" ||
    host === "instance-data" ||
    host === "instance-data.ec2.internal" ||
    host.endsWith(".internal.cloudapp.net")
  ) {
    return true;
  }

  // Unspecified / link-local / AWS IMDSv2 IPv6
  if (
    host === "0.0.0.0" ||
    host === "::" ||
    host === "::0" ||
    host === "fd00:ec2::254" ||
    host.startsWith("fe80:") ||
    host.startsWith("fe9") ||
    host.startsWith("fea") ||
    host.startsWith("feb")
  ) {
    return true;
  }

  // IPv4 dotted-quad check (Node's URL normalizes decimal/octal/hex IPv4 to dotted-quad)
  const ipv4Match = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (ipv4Match) {
    const a = Number(ipv4Match[1]);
    const b = Number(ipv4Match[2]);
    // Block 0.0.0.0/8 (unspecified/this-network) and 169.254.0.0/16 (link-local & cloud metadata)
    if (a === 0) return true;
    if (a === 169 && b === 254) return true;
  }

  // IPv6-mapped IPv4 (e.g. ::ffff:169.254.169.254 -> ::ffff:a9fe:a9fe, ::ffff:0:0)
  if (host.startsWith("::ffff:")) {
    const mapped = host.slice("::ffff:".length);
    if (mapped.startsWith("169.254.") || mapped.startsWith("0.")) return true;
    const hexMatch = /^([0-9a-f]{1,4}):([0-9a-f]{1,4})$/.exec(mapped);
    if (hexMatch) {
      const hi = parseInt(hexMatch[1], 16);
      const a = (hi >> 8) & 0xff;
      const b = hi & 0xff;
      if (a === 0 || (a === 169 && b === 254)) return true;
    }
  }

  return false;
}

function validateProxyTargetUrl(rawUrl: string): URL {
  if (!rawUrl || rawUrl.length > MAX_TARGET_URL_LENGTH) {
    throw new ProxyHttpError(400, "Invalid target gateway URL");
  }
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    throw new ProxyHttpError(400, "Invalid target gateway URL");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new ProxyHttpError(400, "Unsupported target gateway protocol");
  }
  if (parsed.username || parsed.password) {
    throw new ProxyHttpError(
      400,
      "Embedded credentials in target gateway URL are not allowed",
    );
  }
  if (isBlockedTargetHost(parsed.hostname)) {
    throw new ProxyHttpError(
      403,
      "Target gateway host is blocked by proxy security policy",
    );
  }
  return parsed;
}

function isAllowedCorsOrigin(
  origin: string,
  requestHost: string | undefined,
): boolean {
  try {
    const parsed = new URL(origin);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return false;
    }
    if (requestHost && parsed.host.toLowerCase() === requestHost.toLowerCase()) {
      return true;
    }
    const h = parsed.hostname.toLowerCase();
    return h === "localhost" || h === "127.0.0.1" || h === "::1" || h === "[::1]";
  } catch {
    return false;
  }
}

function readRequestBody(req: IncomingMessage, maxBytes: number): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const declaredLen = Number(req.headers["content-length"]);
    if (Number.isFinite(declaredLen) && declaredLen > maxBytes) {
      reject(
        new ProxyHttpError(
          413,
          `Request body exceeds ${Math.round(maxBytes / (1024 * 1024))}MB proxy limit`,
        ),
      );
      return;
    }

    const chunks: Buffer[] = [];
    let totalBytes = 0;
    let settled = false;

    const cleanup = () => {
      req.off("data", onData);
      req.off("end", onEnd);
      req.off("error", onError);
      req.off("aborted", onAborted);
    };

    const fail = (err: Error) => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(err);
    };

    const onData = (chunk: Buffer | string) => {
      const buf = typeof chunk === "string" ? Buffer.from(chunk) : chunk;
      totalBytes += buf.length;
      if (totalBytes > maxBytes) {
        req.pause();
        fail(
          new ProxyHttpError(
            413,
            `Request body exceeds ${Math.round(maxBytes / (1024 * 1024))}MB proxy limit`,
          ),
        );
        return;
      }
      chunks.push(buf);
    };

    const onEnd = () => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(Buffer.concat(chunks, totalBytes));
    };

    const onError = (err: Error) => fail(err);
    const onAborted = () =>
      fail(new ProxyHttpError(499, "Client aborted request body upload"));

    req.on("data", onData);
    req.on("end", onEnd);
    req.on("error", onError);
    req.on("aborted", onAborted);
  });
}

function writeWithBackpressure(
  res: ServerResponse,
  chunk: Buffer,
  signal: AbortSignal,
): Promise<void> {
  if (res.writableEnded || signal.aborted) return Promise.resolve();
  if (res.write(chunk)) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      res.off("drain", done);
      res.off("close", done);
      signal.removeEventListener("abort", done);
      resolve();
    };
    res.once("drain", done);
    res.once("close", done);
    signal.addEventListener("abort", done, { once: true });
  });
}

async function fetchWithValidatedRedirects(params: {
  initialUrl: URL;
  method: string;
  headers: Record<string, string>;
  body: Uint8Array | undefined;
  signal: AbortSignal;
}): Promise<Response> {
  let currentUrl = params.initialUrl;
  let currentMethod = params.method;
  let currentBody = params.body;
  let currentHeaders = { ...params.headers };

  for (let hop = 0; hop <= MAX_PROXY_REDIRECTS; hop++) {
    const response = await fetch(currentUrl.toString(), {
      method: currentMethod,
      headers: currentHeaders,
      body: currentBody,
      signal: params.signal,
      redirect: "manual",
    });

    if (
      response.status >= 300 &&
      response.status < 400 &&
      response.headers.get("location")
    ) {
      const location = response.headers.get("location")!;
      void response.body?.cancel().catch(() => {});
      if (hop === MAX_PROXY_REDIRECTS) {
        throw new ProxyHttpError(502, "Gateway proxy exceeded maximum redirects");
      }
      const nextUrl = validateProxyTargetUrl(
        new URL(location, currentUrl).toString(),
      );
      // Never leak auth headers across origins on redirect
      if (nextUrl.origin !== currentUrl.origin) {
        delete currentHeaders["authorization"];
        delete currentHeaders["x-api-key"];
      }
      if (
        response.status === 303 ||
        ((response.status === 301 || response.status === 302) &&
          currentMethod === "POST")
      ) {
        currentMethod = "GET";
        currentBody = undefined;
        delete currentHeaders["content-type"];
      }
      currentUrl = nextUrl;
      continue;
    }

    return response;
  }

  throw new ProxyHttpError(502, "Gateway proxy redirect failure");
}

function createGatewayProxyMiddleware() {
  return async (
    req: IncomingMessage,
    res: ServerResponse,
    next: () => void,
  ) => {
    const pathname = req.url ? req.url.split("?")[0] : "";
    if (pathname !== "/api/gateway-proxy") {
      next();
      return;
    }

    const originHeader = Array.isArray(req.headers.origin)
      ? req.headers.origin[0]
      : req.headers.origin;
    const hostHeader = Array.isArray(req.headers.host)
      ? req.headers.host[0]
      : req.headers.host;

    if (originHeader) {
      if (!isAllowedCorsOrigin(originHeader, hostHeader)) {
        res.statusCode = 403;
        res.setHeader("Content-Type", "application/json");
        res.end(
          JSON.stringify({
            error: { message: "Cross-origin access to gateway proxy is forbidden" },
          }),
        );
        return;
      }
      res.setHeader("Access-Control-Allow-Origin", sanitizeHeaderValue(originHeader));
      res.setHeader("Vary", "Origin");
    }

    if (req.method === "OPTIONS") {
      res.statusCode = 204;
      res.setHeader("Access-Control-Allow-Methods", "GET, POST, HEAD, OPTIONS");
      res.setHeader(
        "Access-Control-Allow-Headers",
        "Authorization, Content-Type, Accept, x-prism-target-url, x-api-key, anthropic-version",
      );
      res.end();
      return;
    }

    const method = (req.method || "GET").toUpperCase();
    if (!ALLOWED_PROXY_METHODS.has(method)) {
      res.statusCode = 405;
      res.setHeader("Allow", "GET, POST, HEAD, OPTIONS");
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify({ error: { message: `Method ${method} not allowed` } }));
      return;
    }

    const rawTarget = req.headers["x-prism-target-url"];
    const targetUrl = Array.isArray(rawTarget) ? rawTarget[0] : rawTarget;
    if (!targetUrl) {
      res.statusCode = 400;
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({ error: { message: "Missing x-prism-target-url header" } }),
      );
      return;
    }

    let parsed: URL;
    try {
      parsed = validateProxyTargetUrl(targetUrl.trim());
    } catch (err) {
      const status = err instanceof ProxyHttpError ? err.statusCode : 400;
      const msg = err instanceof Error ? err.message : "Invalid target gateway URL";
      res.statusCode = status;
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify({ error: { message: msg } }));
      return;
    }

    const controller = new AbortController();
    let activeReader: ReadableStreamDefaultReader<Uint8Array> | null = null;
    let headersTimer: ReturnType<typeof setTimeout> | null = null;
    let idleTimer: ReturnType<typeof setTimeout> | null = null;
    let timedOutReason: string | null = null;

    const clearTimers = () => {
      if (headersTimer) {
        clearTimeout(headersTimer);
        headersTimer = null;
      }
      if (idleTimer) {
        clearTimeout(idleTimer);
        idleTimer = null;
      }
    };

    const resetIdleTimer = () => {
      if (idleTimer) clearTimeout(idleTimer);
      idleTimer = setTimeout(() => {
        timedOutReason = "Gateway stream idle timeout";
        controller.abort();
        void activeReader?.cancel().catch(() => {});
      }, PROXY_STREAM_IDLE_TIMEOUT_MS);
    };

    // Listen on `res` close (NOT `req` close — in Node 16+, `req` emits 'close'
    // as soon as the POST body finishes reading, which would prematurely abort fetch).
    const onResClose = () => {
      if (!res.writableEnded) {
        controller.abort();
        void activeReader?.cancel().catch(() => {});
      }
    };
    res.on("close", onResClose);

    let upstreamContentType = "";
    try {
      const forwardHeaders: Record<string, string> = {};
      for (const key of ALLOWED_FORWARD_HEADERS) {
        const val = req.headers[key];
        if (typeof val === "string" && val.length > 0) {
          const clean = sanitizeHeaderValue(val);
          if (clean) forwardHeaders[key] = clean;
        }
      }

      const bodyBuf =
        method === "GET" || method === "HEAD"
          ? undefined
          : await readRequestBody(req, MAX_PROXY_BODY_BYTES);

      headersTimer = setTimeout(() => {
        timedOutReason = "Gateway upstream connection timed out";
        controller.abort();
      }, PROXY_HEADERS_TIMEOUT_MS);

      const upstream = await fetchWithValidatedRedirects({
        initialUrl: parsed,
        method,
        headers: forwardHeaders,
        body:
          bodyBuf && bodyBuf.length > 0 ? new Uint8Array(bodyBuf) : undefined,
        signal: controller.signal,
      });

      if (headersTimer) {
        clearTimeout(headersTimer);
        headersTimer = null;
      }

      res.statusCode = upstream.status;
      const contentType = upstream.headers.get("content-type");
      if (contentType) {
        const cleanCt = sanitizeHeaderValue(contentType);
        if (cleanCt) {
          upstreamContentType = cleanCt.toLowerCase();
          res.setHeader("Content-Type", cleanCt);
        }
      }
      res.setHeader("Cache-Control", "no-cache, no-transform");
      res.setHeader("X-Accel-Buffering", "no");
      res.flushHeaders?.();

      if (!upstream.body) {
        res.end();
        return;
      }

      const reader = upstream.body.getReader();
      activeReader = reader;
      let streamFinished = false;
      resetIdleTimer();
      try {
        while (true) {
          const { done, value } = await reader.read();
          if (done) {
            streamFinished = true;
            break;
          }
          resetIdleTimer();
          if (value && !res.writableEnded) {
            await writeWithBackpressure(res, Buffer.from(value), controller.signal);
          }
        }
      } finally {
        activeReader = null;
        if (!streamFinished) {
          await reader.cancel().catch(() => {});
        }
        reader.releaseLock();
      }
      if (!res.writableEnded) {
        res.end();
      }
    } catch (err) {
      if (timedOutReason) {
        if (!res.writableEnded) {
          if (res.headersSent) {
            if (upstreamContentType.includes("text/event-stream")) {
              res.write(
                `data: ${JSON.stringify({
                  error: { message: timedOutReason },
                })}\n\n`,
              );
            }
            res.end();
          } else {
            res.statusCode = 504;
            res.setHeader("Content-Type", "application/json");
            res.end(JSON.stringify({ error: { message: timedOutReason } }));
          }
        }
        return;
      }
      if (controller.signal.aborted || res.writableEnded) {
        if (!res.writableEnded) res.end();
        return;
      }
      if (err instanceof ProxyHttpError && !res.headersSent) {
        res.statusCode = err.statusCode;
        res.setHeader("Content-Type", "application/json");
        res.end(JSON.stringify({ error: { message: err.message } }));
        return;
      }
      const message = err instanceof Error ? err.message : String(err);
      if (res.headersSent) {
        // Headers are already flushed (e.g. mid-stream SSE drop) — NEVER call setHeader/statusCode
        if (upstreamContentType.includes("text/event-stream")) {
          res.write(
            `data: ${JSON.stringify({
              error: { message: `Gateway stream interrupted: ${message}` },
            })}\n\n`,
          );
        }
        res.end();
        return;
      }
      res.statusCode = 502;
      res.setHeader("Content-Type", "application/json");
      res.end(
        JSON.stringify({
          error: { message: `Gateway proxy error: ${message}` },
        }),
      );
    } finally {
      clearTimers();
      res.off("close", onResClose);
    }
  };
}

function prismGatewayProxyPlugin(): Plugin {
  return {
    name: "prism-gateway-proxy",
    configureServer(server) {
      server.middlewares.use(createGatewayProxyMiddleware());
    },
    configurePreviewServer(server) {
      server.middlewares.use(createGatewayProxyMiddleware());
    },
  };
}

export default defineConfig({
  plugins: [react(), prismGatewayProxyPlugin()],
  clearScreen: false,
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  server: {
    host: "0.0.0.0",
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  preview: {
    host: "0.0.0.0",
    port: 1420,
    strictPort: true,
  },
  build: {
    target: ["es2021", "chrome105", "safari15"],
    minify: "esbuild",
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks: {
          "vendor-react": ["react", "react-dom"],
          "vendor-markdown": ["react-markdown", "remark-gfm"],
          "vendor-sandbox": ["sucrase"],
        },
      },
    },
  },
});
