// 职责：通过真实非回环网卡访问 LAN 服务，验证 PTY 输入禁用及后端拒绝。
// 边界与依赖：独立临时服务仅在本次验收期间监听 LAN，不操作远端机器。
// 核心不变量：实际连接来源必须非回环；界面提示与 ACC-040 同时成立。
import assert from "node:assert/strict";
import { networkInterfaces } from "node:os";
import { withApp, navigate, screenshot, until } from "./fixture.mjs";
import { openTerminal } from "./terminal.mjs";
import { makeWorkspace, bindWorkspace } from "../lib/tools.mjs";

export async function lanTerminal() {
  const host = Object.values(networkInterfaces()).flat().find((item) => item && !item.internal && item.family === "IPv4" && /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(item.address))?.address;
  if (!host) return { status: "UNTESTED", reason: "没有用于真实非回环连接的私有 IPv4 网卡" };
  return withApp("lan-terminal", async (app) => {
    const root = makeWorkspace(app.tmpRoot, "lan-workspace", { "notes.txt": "LAN boundary\n" });
    const chat = await app.client.command("create_conversation", { title: "LAN terminal boundary" });
    await bindWorkspace(app, chat.id, root, "collaborate");
    await navigate({ ...app, server: { ...app.server, baseUrl: `http://${host}:${app.server.port}` } });
    await openTerminal(app, chat);
    await until(() => app.page.evaluate("!!document.querySelector('[data-testid=interactive-terminal] [role=note]')"), "visible LAN terminal boundary notice");
    assert.equal(await app.page.evaluate("document.querySelector('[data-testid=interactive-terminal] input').disabled"), true);
    const denied = await app.page.evaluate(`(async () => {
      const session = await (await fetch('/api/auth/session')).json();
      const response = await fetch('/api/command', {method:'POST',headers:{'Content-Type':'application/json','X-Noexp-Csrf':session.csrfToken},body:JSON.stringify({cmd:'write_terminal',args:{execId:'nonexistent-lan-session',input:'denied'}})});
      return {status:response.status,body:await response.json()};
    })()`);
    assert.notEqual(denied.status, 200);
    assert.equal(denied.body.code, "ACC-040");
    assert.equal((await app.client.command("list_terminal_sessions")).length, 0);
    await screenshot(app.page, "lan-disabled-pty");
    return { inputDisabled: true, denial: denied.body.code, actualNonLoopbackConnection: true, sessions: 0 };
  }, { extraArgs: ["--lan"] });
}
