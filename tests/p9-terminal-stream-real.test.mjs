/**
 * 职责：验证真实交互终端的实时输出只由一个订阅写入共享记录。
 * 边界与依赖：运行隔离 Chromium、HTTP 服务和实际 PTY，不替换终端或事件传输。
 * 核心不变量：命令仍在运行时每个输出块只出现一次，关闭面板后进程被回收。
 */
import assert from 'node:assert/strict';
import { mkdtemp, mkdir, rm } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { ShellClient } from '../bench/lib/client.mjs';
import { startServer } from '../bench/lib/server.mjs';
import { serverBinary } from '../scripts/lib/server-binary.mjs';
import { ensureTestDistDir } from './helpers/dist.mjs';
import { chromiumExecutable, clickElement, selectHistoryItem, startTestChromium, until } from './helpers/chromium.mjs';
import { deferCleanup } from './helpers/cleanup.mjs';

test('[P9-PTY-STREAM] mounted terminal renders each live chunk once before completion', { timeout: 90_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip('No isolated Chromium available');
  const dir = await mkdtemp(path.join(os.tmpdir(), 'noexp-pty-stream-'));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  let server, client, browser;
  deferCleanup(t, async () => { await browser?.stop(); client?.close(); await server?.stop(); });
  server = await startServer({ binary: serverBinary().path, distDir: await ensureTestDistDir(path.join(dir, 'dist')), dataDir: path.join(dir, 'data') });
  client = new ShellClient(server.port);
  await client.openSession();
  const chat = await client.command('create_conversation', { title: 'Live terminal output' });
  await client.command('set_conversation_permission', { conversationId: chat.id, mode: 'collaborate' });
  const cwd = path.join(dir, 'workspace');
  await mkdir(cwd);
  await client.command('bind_workspace', { conversationId: chat.id, workspaceRoot: cwd });
  browser = await startTestChromium(executable, path.join(dir, 'chromium'));
  const page = await browser.open('about:blank');
  await page.call('Runtime.enable'); await page.call('Page.enable');
  await page.call('Page.addScriptToEvaluateOnNewDocument', { source: 'localStorage.setItem("noexp-locale", "en")' });
  await page.call('Page.navigate', { url: server.baseUrl });
  await selectHistoryItem(page, chat.title);
  await clickElement(page, 'header button[aria-label="Toggle right workspace"]');
  await until(() => page.evaluate('!!document.querySelector(".workspace-tool-tabs")'), 'workspace tabs ready');
  await page.evaluate('[...document.querySelectorAll(".workspace-tool-tabs button")].find(b => b.textContent.trim() === "Terminal").click()');
  await page.evaluate('[...document.querySelectorAll("button")].find(b => b.textContent.trim() === "Interactive").click()');
  await until(() => page.evaluate('!!document.querySelector("[data-testid=interactive-terminal] input")'), 'interactive terminal form ready');
  await page.evaluate('document.querySelector("[data-testid=interactive-terminal] input").focus()');
  await page.call('Input.insertText', { text: 'printf pty-stream-once; sleep 30' });
  await clickElement(page, '[data-testid=interactive-terminal] form button[type=submit]');
  const ask = await until(async () => (await client.command('list_pending_asks'))[0], 'real terminal command approval');
  await client.command('resolve_ask', { requestId: ask.requestId, approved: true, decision: { decision: 'approve_once' }, note: null });
  await until(() => page.evaluate('document.querySelector("[data-testid=interactive-terminal]")?.innerText.includes("pty-stream-once")'), 'live PTY output visible');
  const output = await page.evaluate('document.querySelector("[data-testid=interactive-terminal]").innerText');
  assert.equal(output.split('pty-stream-once').length - 1, 1, output);
  assert.equal((await client.command('list_terminal_sessions')).length, 1, 'check precedes command completion');
  await clickElement(page, 'header button[aria-label="Toggle right workspace"]');
  await until(async () => (await client.command('list_terminal_sessions')).length === 0, 'closing the panel reaps attached process');
});
