// CREAO-05: local slide decks. The outline parser, the standalone HTML and the PowerPoint writer run
// as the real module in Node; the editor runs as the real React component in an isolated headless
// Chromium, whose real downloads (PDF, PPTX, HTML, MD) land in a temporary folder and are read back.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { inflateRawSync } from "node:zlib";
import postcss from "postcss";
import tailwindcss from "tailwindcss";
import { build } from "vite";
import { chromiumExecutable, clickButton, downloadedFile, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

const OUT_DIR = path.resolve(".test-cache/creao-slides");
const FONTS = { title: "Georgia, serif", body: "system-ui, sans-serif", mono: "monospace" };

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

/** Reads every entry of a ZIP archive (stored or deflated) through its central directory. */
function unzip(buffer) {
  let end = buffer.length - 22;
  while (end >= 0 && buffer.readUInt32LE(end) !== 0x06054b50) end -= 1;
  assert.ok(end >= 0, "the export must be a ZIP archive");
  const count = buffer.readUInt16LE(end + 10);
  let offset = buffer.readUInt32LE(end + 16);
  const files = new Map();
  for (let i = 0; i < count; i += 1) {
    const method = buffer.readUInt16LE(offset + 10);
    const size = buffer.readUInt32LE(offset + 20);
    const nameLength = buffer.readUInt16LE(offset + 28);
    const extra = buffer.readUInt16LE(offset + 30) + buffer.readUInt16LE(offset + 32);
    const name = buffer.toString("utf8", offset + 46, offset + 46 + nameLength);
    const local = buffer.readUInt32LE(offset + 42);
    const start = local + 30 + buffer.readUInt16LE(local + 26) + buffer.readUInt16LE(local + 28);
    const data = buffer.subarray(start, start + size);
    files.set(name, (method === 8 ? inflateRawSync(data) : data).toString("utf8"));
    offset += 46 + nameLength + extra;
  }
  return files;
}

test("[CREAO-05] an outline keeps Chinese, CRLF pages and inert HTML through the standalone export, and a slides fence opens in Studio", async () => {
  const slides = await bundleAndImport(OUT_DIR, "src/features/preview/slides.ts", "slides.mjs");
  const deck = slides.parseSlides("# 架构 & 治理\r\n验证变更\r\n---\r\n# 发布 <v2>\r\n<script>danger()</script>");
  assert.deepEqual(deck, [
    { title: "架构 & 治理", body: "验证变更" },
    { title: "发布 <v2>", body: "<script>danger()</script>" },
  ]);
  assert.deepEqual(slides.parseSlides("\n---\n   "), [], "blank pages are dropped");

  const html = slides.slidesHtml(deck, "paper", FONTS);
  assert.match(html, /<title>架构 &amp; 治理<\/title>/);
  assert.match(html, /&lt;script&gt;danger\(\)&lt;\/script&gt;/);
  assert.doesNotMatch(html, /<script>/, "user text never becomes markup");
  assert.match(html, /1 \/ 2/);
  assert.match(html, /Georgia, serif/, "the title font comes from the caller's font tokens");

  const markdown = await bundleAndImport(OUT_DIR, "src/core/markdown.ts", "markdown.mjs");
  const found = markdown.extractPreviewableArtifacts("Here it is\n```slides\n# Roadmap\nQ1\n---\n# Risks\n```\n", "m1");
  assert.equal(found.length, 1);
  assert.equal(found[0].language, "slides");
  assert.equal(found[0].title, "Roadmap");
});

test("[CREAO-05] the PowerPoint export is a real deck with one editable slide per outline page", async () => {
  const slides = await bundleAndImport(OUT_DIR, "src/features/preview/slides.ts", "slides.mjs");
  const deck = slides.parseSlides("# 架构 & 治理\n验证变更\n---\n# Release <v2>\nShip it");
  const blob = await slides.slidesPptx(deck, "ink");
  const files = unzip(Buffer.from(await blob.arrayBuffer()));
  assert.ok(files.has("ppt/presentation.xml"));
  const slideFiles = [...files.keys()].filter((name) => /^ppt\/slides\/slide\d+\.xml$/.test(name)).sort();
  assert.deepEqual(slideFiles, ["ppt/slides/slide1.xml", "ppt/slides/slide2.xml"]);
  assert.match(files.get("ppt/slides/slide1.xml"), /<a:t>架构 &amp; 治理<\/a:t>/, "titles stay editable text");
  assert.match(files.get("ppt/slides/slide2.xml"), /<a:t>Release &lt;v2&gt;<\/a:t>/);
  assert.match(files.get("ppt/slides/slide2.xml"), /<a:t>Ship it<\/a:t>/);
  assert.match(files.get("ppt/slides/slide1.xml"), /1B1B19/i, "the Ink background is written into the slide");
});

const DELEGATE_PAYLOAD = JSON.stringify({
  status: "completed", conclusion: "Checked the release notes", evidence: [{ refId: "ref-1", label: "notes" }], role: "reviewer",
});

const HARNESS = `
import React from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { SlideEditor } from "@/features/preview/SlideEditor";
import { ChatMessageItem } from "@/features/chat/ChatMessageItem";
import { forgetConversationSlideDrafts, keepSlideDraftsOf, keepSlideDraftsOfMessages } from "@/core/slideDrafts";

const w = window as unknown as Record<string, unknown> & { drafts: string[]; decks: unknown[] };
w.drafts = [];
w.decks = [];
w.slideDrafts = { forgetConversationSlideDrafts, keepSlideDraftsOf, keepSlideDraftsOfMessages };
const initial = "# Quarterly review\\nRevenue grew\\n---\\n# 下一步\\n招聘两名工程师";
const payload = ${JSON.stringify(DELEGATE_PAYLOAD)};
const message = (id: string, content: string) => ({
  id, conversationId: "conv-1", parentId: "u1", childrenIds: [], activeChildId: null, role: "assistant",
  model: "gpt-6.2", botId: null, content, reasoning: null, mutedFromContext: false, tokenCount: 3,
  attachments: [], tokenUsage: null, createdAt: "2026-12-02T00:00:00Z",
});
const item = (msg: ReturnType<typeof message>) => (
  <ChatMessageItem
    {...({ msg, parentId: "u1", siblings: [], siblingIndex: 0, hasSiblings: false, branchDir: undefined,
      isStreamingThis: false, harnessPhase: "completed", onSwitchBranch() {}, onRetryWithModel() {}, onToggleMute() {},
      onPreviewArtifact: (artifact: unknown) => w.decks.push(artifact), onMeasureHeight() {} } as never)}
  />
);
createRoot(document.getElementById("root")!).render(
  <I18nProvider>
    <div id="editor" style={{ width: 720, height: 900 }}>
      <SlideEditor owner={{ conversationId: "conv-1", messageId: "msg-1" }} documentId="deck-1" initial={initial} onDraft={(text) => w.drafts.push(text)} />
    </div>
    <div id="mixed">{item(message("msg-mixed", "<untrusted_tool_output tool=\\"delegate\\">" + payload + "</untrusted_tool_output>\\n\\n# Release plan\\nShip on Friday"))}</div>
    <div id="only">{item(message("msg-only", "<untrusted_tool_output tool=\\"delegate\\">" + payload + "</untrusted_tool_output>"))}</div>
  </I18nProvider>,
);
`;

async function buildPage(dir) {
  await mkdir(OUT_DIR, { recursive: true });
  const entry = path.join(OUT_DIR, "slides-entry.tsx");
  await writeFile(entry, HARNESS);
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: dir,
      emptyOutDir: false,
      minify: false,
      lib: { entry, formats: ["iife"], name: "SlidesHarness", fileName: () => "slides.js" },
      rollupOptions: { output: { inlineDynamicImports: true } },
    },
  });
  const source = await readFile(path.resolve("src/index.css"), "utf8");
  const css = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(source, {
    from: path.resolve("src/index.css"),
  });
  await writeFile(path.join(dir, "slides.css"), css.css);
  const html = path.join(dir, "slides.html");
  await writeFile(
    html,
    `<!doctype html><html class="light" data-theme-preset="paper"><head><meta charset="utf-8"><link rel="stylesheet" href="slides.css"></head>` +
      `<body><div id="root"></div><script src="slides.js"></script></body></html>`,
  );
  return pathToFileURL(html).href;
}

async function replaceOutline(page, text) {
  await page.evaluate(`(() => { const box = document.querySelector('#editor textarea'); box.focus(); box.select(); })()`);
  await page.call("Input.insertText", { text });
}

/** True when the preview canvas has text-coloured pixels inside the title area, i.e. it really drew. */
const CANVAS_DREW = `(() => {
  const canvas = document.querySelector('#editor canvas');
  if (!canvas || canvas.width !== 1440) return false;
  const data = canvas.getContext('2d').getImageData(78, 175, 900, 90).data;
  for (let i = 0; i < data.length; i += 4) if (data[i] < 120 && data[i + 1] < 120 && data[i + 2] < 120) return true;
  return false;
})()`;

test("[CREAO-05] the slide editor previews, keeps its draft on this device until its chat or message is gone, drafts in chat, downloads PDF, PPTX, HTML and MD, and builds a reply deck from the visible text", { timeout: 180_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-slides-"));
  const downloads = path.join(dir, "downloads");
  await mkdir(downloads);
  let browser;
  try {
    const url = await buildPage(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });

    await until(() => page.evaluate(CANVAS_DREW), "the first page should be drawn on the preview canvas");
    assert.equal(await page.evaluate(`document.querySelector('#editor canvas').getAttribute('aria-label')`), "Quarterly review");
    assert.match(await page.evaluate(`document.querySelector('#editor').textContent`), /1 \/ 2/);
    await clickButton(page, "#editor", "Next slide");
    await until(() => page.evaluate(`document.querySelector('#editor canvas').getAttribute('aria-label') === '下一步'`),
      "Next slide shows the second page");

    // Every export is a real file written by the browser.
    await clickButton(page, "#editor", "PDF");
    const pdf = await downloadedFile(downloads, "Quarterly-review.pdf");
    assert.equal(pdf.subarray(0, 5).toString(), "%PDF-");
    assert.equal(pdf.toString("latin1").match(/\/Type \/Page\b/g)?.length, 2, "one PDF page per slide");
    await clickButton(page, "#editor", "PPTX");
    const pptx = unzip(await downloadedFile(downloads, "Quarterly-review.pptx"));
    assert.match(pptx.get("ppt/slides/slide2.xml"), /<a:t>下一步<\/a:t>/);
    await clickButton(page, "#editor", "HTML");
    assert.match((await downloadedFile(downloads, "Quarterly-review.html")).toString(), /<h1>下一步<\/h1>/);
    await clickButton(page, "#editor", "MD");
    assert.match((await downloadedFile(downloads, "Quarterly-review.md")).toString(), /^# Quarterly review\n/);

    // An edit is kept on this device: after a reload the editor opens the edited outline.
    await replaceOutline(page, "# Edited deck\nOnly page");
    await until(() => page.evaluate(`document.querySelector('#editor canvas').getAttribute('aria-label') === 'Edited deck'`),
      "the preview follows the edited outline");
    await page.call("Page.reload");
    await until(() => page.evaluate(`document.querySelector('#editor textarea')?.value === '# Edited deck\\nOnly page'`),
      "the edited outline survives a reload");

    // Draft in chat hands the outline to the composer instead of sending anything.
    await clickButton(page, "#editor", "Draft in chat");
    const drafts = await page.evaluate("window.drafts");
    assert.equal(drafts.length, 1);
    assert.match(drafts[0], /fenced code block marked slides/);
    assert.match(drafts[0], /# Edited deck\nOnly page$/);

    // A page too long for the canvas is reported, and the PDF refuses it instead of clipping text.
    await replaceOutline(page, "# Long\n" + "word ".repeat(4000));
    await until(() => page.evaluate(`[...document.querySelectorAll('#editor [role=alert]')].some((el) => el.textContent.includes('Page 1 has too much text'))`),
      "an overflowing page is reported");
    await clickButton(page, "#editor", "PDF");
    await until(() => page.evaluate(`[...document.querySelectorAll('#editor [role=alert]')].some((el) => el.textContent.startsWith('Export failed'))`),
      "the PDF export reports the overflowing page");
    assert.equal(existsSync(path.join(downloads, "Long.pdf")), false);

    // An empty outline leaves nothing to preview or export.
    await replaceOutline(page, "  \n---\n");
    await until(() => page.evaluate(`!document.querySelector('#editor canvas')`), "an empty outline has no preview");
    assert.equal(await page.evaluate(`[...document.querySelectorAll('#editor button')].find((b) => b.textContent === 'PPTX').disabled`), true);

    // A draft is keyed by its conversation and message and goes away with either of them.
    const draftKeys = `Object.keys(localStorage).filter((key) => key.startsWith('noexp-slides:')).sort()`;
    assert.deepEqual(await page.evaluate(draftKeys), ["noexp-slides:conv-1/msg-1/deck-1"]);
    await page.evaluate(`localStorage.setItem('noexp-slides:deck-1', '{"source":"old"}'); localStorage.setItem('noexp-slides:conv-2/msg-9/deck-9', '{"source":"gone"}')`);
    assert.equal(await page.evaluate(`window.slideDrafts.keepSlideDraftsOf(['conv-1'])`), 2,
      "drafts of conversations that no longer exist, and unowned drafts, are removed");
    assert.equal(await page.evaluate(`window.slideDrafts.keepSlideDraftsOfMessages('conv-1', ['u1', 'msg-1'])`), 0);
    assert.deepEqual(await page.evaluate(draftKeys), ["noexp-slides:conv-1/msg-1/deck-1"]);
    assert.equal(await page.evaluate(`window.slideDrafts.keepSlideDraftsOfMessages('conv-1', ['u1'])`), 1,
      "a draft whose message was dropped from the tree is removed");
    await replaceOutline(page, "# Again\nKept until the chat is deleted");
    assert.deepEqual(await page.evaluate(draftKeys), ["noexp-slides:conv-1/msg-1/deck-1"]);
    assert.equal(await page.evaluate(`window.slideDrafts.forgetConversationSlideDrafts('conv-1')`), 1);
    assert.deepEqual(await page.evaluate(draftKeys), []);
    await page.call("Page.reload");
    await until(() => page.evaluate(`document.querySelector('#editor textarea')?.value.startsWith('# Quarterly review')`),
      "after its conversation is deleted the deck opens from the reply again");

    // A reply deck is built from the text the message shows, never the delegate payload behind its cards.
    const label = "Turn this reply into slides";
    assert.equal(await page.evaluate(`!!document.querySelector('#only [data-testid=delegate-result-card]')`), true);
    assert.equal(await page.evaluate(`!!document.querySelector('#only button[aria-label="${label}"]')`), false,
      "a reply that is only a delegate result offers no deck");
    await page.evaluate(`document.querySelector('#mixed button[aria-label="${label}"]').focus()`);
    await clickButton(page, "#mixed", label);
    const decks = await page.evaluate("window.decks");
    assert.equal(decks.length, 1);
    assert.equal(decks[0].code, "# Release plan\nShip on Friday");
    assert.equal(decks[0].conversationId, "conv-1");
    assert.equal(decks[0].messageId, "msg-mixed");
    assert.deepEqual(errors, []);
  } finally {
    await browser?.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
