// 职责：验证首页配方真实输入、下载、重新导入与暂停的定时任务。
// 边界与依赖：生产页面、实际 SQLite 与隔离下载目录；不替代解析器或文件 API。
// 核心不变量：下载文件内容往返保持指令，畸形输入不落库，定时配方不能自动启动。
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { downloadedFile } from "../../tests/helpers/chromium.mjs";
import { clickElement, navigate, screenshot, typeText, until, withApp } from "./fixture.mjs";

export async function recipeRoundTrip() {
  return withApp("recipes", async (app) => {
    const { page, client, tmpRoot } = app;
    const downloads = path.join(tmpRoot, "downloads");
    await mkdir(downloads);
    await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
    await navigate(app);
    const panel = '[data-testid=home-import-recipe-panel]';
    const open = async () => { await clickElement(page, '[data-testid=home-import-recipe]'); await until(() => page.evaluate(`!!document.querySelector('${panel}')`), "recipe editor opens"); };
    const importText = async (text) => { await page.evaluate(`document.querySelector('${panel} textarea').select()`); await typeText(page, `${panel} textarea`, text); await clickElement(page, `${panel} div:last-child button:last-child`); };
    const initial = await client.command("list_skills");
    await open();
    assert.equal(await page.evaluate(`document.querySelector('${panel} div:last-child button:last-child').disabled`), true);
    await importText("{invalid");
    await until(() => page.evaluate(`!!document.querySelector('${panel} [role=alert]')`), "invalid recipe remains visibly rejected");
    assert.deepEqual(await client.command("list_skills"), initial);
    await clickElement(page, `${panel} div:last-child button:first-child`);
    const expected = { id: "app-eval-recipe", title: "Application round trip", systemPrompt: "Preserve this instruction exactly. 中文。", category: "custom", tags: ["roundtrip"] };
    await open(); await importText(JSON.stringify(expected));
    await until(() => page.evaluate(`!document.querySelector('${panel}')`), "valid recipe closes editor");
    await until(async () => (await client.command("list_skills")).some((skill) => skill.id === expected.id), "actual skill was saved");
    await clickElement(page, '[data-testid=home-export-recipe]');
    const exported = JSON.parse((await downloadedFile(downloads, "noexp-recipe.json")).toString("utf8"));
    assert.equal(exported.length, 1);
    for (const [key, value] of Object.entries(expected)) assert.deepEqual(exported[0][key], value);
    await client.command("delete_skill", { skillId: expected.id });
    assert.equal((await client.command("list_skills")).some((skill) => skill.id === expected.id), false);
    await open();
    const doc = await page.call("DOM.getDocument");
    const node = await page.call("DOM.querySelector", { nodeId: doc.root.nodeId, selector: 'input[type=file][accept*="json"]' });
    assert.ok(node.nodeId, "real recipe file input exists");
    await page.call("DOM.setFileInputFiles", { nodeId: node.nodeId, files: [path.join(downloads, "noexp-recipe.json")] });
    await until(() => page.evaluate(`!document.querySelector('${panel}')`), "downloaded file imports through browser File API");
    const restored = (await client.command("list_skills")).find((skill) => skill.id === expected.id);
    for (const [key, value] of Object.entries(expected)) assert.deepEqual(restored[key], value);
    const schedule = { format: "noexp.schedule", version: 1, job: { name: "Paused imported recipe", prompt: "Read the workspace", skillId: null, roleId: null, model: null, trigger: { kind: "interval", secs: 3600 }, tags: [] } };
    await open(); await importText(JSON.stringify(schedule));
    await until(() => page.evaluate(`!document.querySelector('${panel}')`), "schedule recipe imports");
    const saved = (await client.command("list_schedule_jobs")).find((job) => job.name === schedule.job.name);
    assert.ok(saved); assert.equal(saved.enabled, false); assert.equal(saved.runCount, 0);
    const image = await screenshot(page, "recipe-roundtrip");
    return { downloadedAndReimported: true, malformedRejected: true, emptyDisabled: true, schedulePaused: true, image };
  });
}
