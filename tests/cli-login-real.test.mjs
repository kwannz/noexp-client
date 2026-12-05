// 职责：运行实际 noexp login，验证 OAuth 成功、拒绝、取消与共享凭据文件。
// 边界与依赖：仅外部账户网关使用既有 HTTP 协议对端，CLI/Server/SQLite 均真实运行。
// 核心不变量：不打开用户浏览器；授权 URL 与凭据仅驻内存；所有子进程等待退出。
import assert from "node:assert/strict";
import { spawn, execFileSync } from "node:child_process";
import { mkdtemp, rm, stat } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { startAccountAndModelGateway } from "./helpers/accountGateway.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { until } from "./helpers/chromium.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { ShellClient } from "../bench/lib/client.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";

for (const outcome of ["success", "declined", "cancelled"]) {
  test(`APP-QA-BENCH-01 actual CLI login ${outcome} and shared 0600 file`, { timeout: 90000 }, async (t) => {
    const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-cli-login-"));
    deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
    const peer = await startAccountAndModelGateway(t);
    const binary = serverBinary({ binary: "noexp" }).path;
    const env = { ...process.env, NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file", NOEXP_TEST_GATEWAY_ADDR: `127.0.0.1:${peer.port}` };
    const child = spawn(binary, ["--db", path.join(dir, "cli.db"), "login", "--no-open", "--device-name", "CLI application acceptance"], { env, stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "", stderr = "";
    child.stdout.on("data", (data) => { stdout += data; });
    child.stderr.on("data", (data) => { stderr += data; });
    const ended = new Promise((resolve, reject) => { child.once("error", reject); child.once("close", (code) => resolve(code)); });
    deferCleanup(t, async () => { if (child.exitCode === null && child.signalCode === null) child.kill("SIGTERM"); await ended; });
    const started = await until(() => {
      for (const line of stdout.split("\n").slice(0, -1)) { const frame = JSON.parse(line); if (frame.authorizeUrl) return frame; }
      assert.equal(child.exitCode, null, `login failed before start: ${stderr}`);
      return false;
    }, "real CLI publishes authorization URL");
    if (outcome === "success") {
      const response = await fetch(started.authorizeUrl);
      assert.equal(response.status, 200);
    } else if (outcome === "declined") {
      const authorization = new URL(started.authorizeUrl);
      const callback = new URL(authorization.searchParams.get("redirect_uri"));
      callback.searchParams.set("state", authorization.searchParams.get("state"));
      callback.searchParams.set("error", "access_denied");
      await fetch(callback);
    } else child.kill("SIGINT");
    const result = await Promise.race([ended, new Promise((_, reject) => { const timer = setTimeout(() => reject(new Error("CLI login did not exit")), 15000); timer.unref(); })]);
    assert.equal(result, outcome === "success" ? 0 : 130, stderr);
    const status = JSON.parse(execFileSync(binary, ["--db", path.join(dir, "cli.db"), "status"], { env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }));
    assert.equal(status.hasApiKey, outcome === "success");
    assert.equal((await stat(path.join(dir, ".noexp_secret"))).mode & 0o777, 0o600);
    if (outcome === "success") {
      const server = await startServer({ binary: serverBinary().path, distDir: await ensureTestDistDir(path.join(dir, "dist")), dataDir: dir, dbName: "web.db", gatewayPort: peer.port });
      deferCleanup(t, () => server.stop());
      const client = new ShellClient(server.port, server.testGatewayAddress);
      deferCleanup(t, () => client.close());
      await client.openSession();
      assert.equal((await client.command("get_config")).hasApiKey, true, "different databases in one directory read the same local secret file");
    }
  });
}
