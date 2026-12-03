// M14B-FIXTURE-01: only fixed, non-sensitive pages may be exposed by the opt-in HTTPS tunnel.
import { randomUUID } from "node:crypto";
import http from "node:http";
import { performance } from "node:perf_hooks";

export async function startBrowserFixture({ publicOrigin, port, release }) {
  const origin = new URL(publicOrigin);
  if (origin.protocol !== "https:" || origin.username || origin.password
    || origin.pathname !== "/" || origin.search || origin.hash) {
    throw new Error("M14b requires an HTTPS fixture origin without a path or credentials");
  }
  if (!Number.isInteger(port) || port < 0 || port > 65535) throw new Error("Invalid M14b fixture port");
  const readyToken = "NOEXP_M14B_READY_" + randomUUID();
  const sites = ["S1", "S2", "S3"].map((label) => {
    const arrived = Promise.withResolvers();
    return { label, hits: [], arrival: arrived.promise, arrived: arrived.resolve,
      url: new URL("/page-" + label, origin).href };
  });
  const server = http.createServer((req, res) => {
    res.setHeader("cache-control", "no-store");
    if (req.method !== "GET") { res.writeHead(405); res.end(); return; }
    if (req.url === "/__health") { res.writeHead(200); res.end(readyToken); return; }
    const site = sites.find((item) => req.url === "/page-" + item.label);
    if (!site) { res.writeHead(404); res.end(); return; }
    const hit = { label: site.label, tStart: performance.now(), tEnd: null };
    site.hits.push(hit);
    site.arrived();
    const send = () => {
      if (res.writableEnded || res.destroyed) return;
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end("<!doctype html><title>Site " + site.label + "</title><h1>SITE_" + site.label + "_OK</h1>");
      hit.tEnd = performance.now();
    };
    // A serialized browser still completes, leaving the original overlap assertion to fail.
    const deadline = setTimeout(send, 6000);
    res.once("close", () => clearTimeout(deadline));
    release.then(() => { clearTimeout(deadline); send(); });
  });
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", resolve);
  });
  let closing;
  return {
    sites, readyToken,
    localOrigin: "http://127.0.0.1:" + server.address().port,
    async verifyPublic() {
      const response = await fetch(new URL("/__health", origin), {
        redirect: "error", signal: AbortSignal.timeout(15_000),
      });
      if (!response.ok || await response.text() !== readyToken) {
        throw new Error("M14b HTTPS origin does not reach this run's fixed fixture");
      }
    },
    close() {
      return closing ??= new Promise((resolve, reject) => {
        server.close((error) => error ? reject(error) : resolve());
        server.closeAllConnections();
      });
    },
  };
}
