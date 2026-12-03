// CREAO-08: Preview's local video studio. The timeline and the `/video` command run as the real modules
// in Node; the studio runs as the real React component inside the real Preview pane in an isolated
// headless Chromium. Its input takes real image files, its MediaRecorder writes a real video that the
// browser downloads into a temporary folder, and FFmpeg decodes that file to check its frames.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { pathToFileURL } from "node:url";
import postcss from "postcss";
import tailwindcss from "tailwindcss";
import { build } from "vite";
import { chromiumExecutable, clickButton, downloadedFile, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("creao-video");

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

function binary(name) {
  try {
    execFileSync(name, ["-version"], { stdio: "ignore" });
    return name;
  } catch {
    return null;
  }
}

test("[CREAO-08] the timeline keeps each image for its duration in the edited order, and /video opens the conversation's studio", async () => {
  const video = await bundleAndImport(OUT_DIR, "src/features/preview/localVideo.ts", "video.mjs");
  const edited = [{ id: "third", seconds: 0.75 }, { id: "first", seconds: 1.5 }];
  const timeline = video.createTimeline(edited);
  assert.equal(timeline.duration, 2.25);
  assert.equal(edited[timeline.frameAt(0)].id, "third");
  assert.equal(edited[timeline.frameAt(0.749)].id, "third");
  assert.equal(edited[timeline.frameAt(0.75)].id, "first");
  assert.equal(edited[timeline.frameAt(9)].id, "first", "the last image holds until the end");
  assert.throws(() => video.createTimeline([{ seconds: 0 }]), RangeError);
  assert.throws(() => video.createTimeline([{ seconds: Number.NaN }]), RangeError);
  assert.throws(() => video.createTimeline([]), RangeError);

  const artifact = video.videoStudioArtifact("conv-1", "Local video studio");
  assert.equal(artifact.language, "video");
  assert.equal(artifact.conversationId, "conv-1");
  assert.equal(artifact.messageId, undefined, "the studio edits device images, not a message");
  assert.equal(artifact.localTool, true, "Preview keeps the studio pinned for its conversation");

  const commands = await bundleAndImport(OUT_DIR, "src/features/chat/composerCommands.ts", "commands.mjs");
  let opened = 0;
  const list = commands.composerCommands({ onOpenVideo: () => { opened += 1; } });
  const found = commands.findDraftCommand("Title\n/video ", list);
  assert.equal(found.command.name, "/video");
  assert.equal(found.remainingDraft, "Title\n");
  found.command.run();
  assert.equal(opened, 1);
  assert.equal(commands.composerCommands({}).find((item) => item.name === "/video").run, undefined,
    "without a conversation the command is listed as unavailable");
});

// The pane is driven by the real Preview selection over the real chat store: conv-1 has two replies with
// HTML artifacts, conv-2 has none. `choose`, `forget` and `reconcile` are the hook's own.
const HARNESS = `
import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { LiveStudioPane } from "@/features/preview/LiveStudioPane";
import { videoStudioArtifact } from "@/features/preview/localVideo";
import { usePreviewSelection } from "@/app/usePreviewSelection";
import { useChatStore } from "@/features/chat/store";

const reply = (conversationId: string, id: string, content: string) => ({ id, role: "assistant", content, conversationId });
const page = (title: string) => "\\u0060\\u0060\\u0060html\\n<title>" + title + "</title><p>" + title + "</p>\\n\\u0060\\u0060\\u0060";
function setReplies(id: string, replies: ReturnType<typeof reply>[]) {
  const conversation = { id, title: id, parentConversationId: null };
  useChatStore.getState().updateTree({ conversation, nodes: Object.fromEntries(replies.map((m) => [m.id, m])),
    activePath: replies } as never, id);
}
setReplies("conv-1", [reply("conv-1", "msg-1", page("First page")), reply("conv-1", "msg-2", page("Second page"))]);
setReplies("conv-2", []);
const studioCount = () => document.querySelectorAll("#pane input[type=file]").length;
function Harness() {
  const [root, setRoot] = useState("conv-1");
  const preview = usePreviewSelection(root, (error) => { throw error; });
  useEffect(() => {
    Object.assign(window, {
      root: setRoot,
      studio: () => preview.choose(videoStudioArtifact(root, "Local video studio")),
      version: (index: number) => preview.choose(preview.versions[index]),
      addReply: (id: string, title: string) => setReplies("conv-1", [...useChatStore.getState().trees["conv-1"].activePath as never[], reply("conv-1", id, page(title))]),
      rootNow: root,
      forget: preview.forget,
      reconcile: (ids: string[]) => preview.reconcile(ids.map((id) => ({ id })) as never),
      studioCount,
    });
  });
  return (
    <div id="pane" style={{ position: "relative", width: 900, height: 900 }}>
      <LiveStudioPane open visible widthPx={900} isDragging={false} isMaximized={false} resolvedTheme="light"
        artifact={preview.artifact} artifacts={preview.versions} videoConversations={preview.studios}
        onSelectArtifact={preview.choose} onErrorCountChange={() => {}} />
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<I18nProvider><Harness /></I18nProvider>);
`;

async function buildPage(dir) {
  await mkdir(OUT_DIR, { recursive: true });
  const entry = path.join(OUT_DIR, "video-entry.tsx");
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
      lib: { entry, formats: ["iife"], name: "VideoHarness", fileName: () => "video.js" },
      rollupOptions: { output: { inlineDynamicImports: true } },
    },
  });
  const source = await readFile(path.resolve("src/index.css"), "utf8");
  const css = await postcss([tailwindcss(path.resolve("tailwind.config.ts"))]).process(source, {
    from: path.resolve("src/index.css"),
  });
  await writeFile(path.join(dir, "video.css"), css.css);
  const html = path.join(dir, "video.html");
  await writeFile(
    html,
    `<!doctype html><html class="light" data-theme-preset="paper"><head><meta charset="utf-8"><link rel="stylesheet" href="video.css"></head>` +
      `<body><div id="root"></div><script src="video.js"></script></body></html>`,
  );
  return pathToFileURL(html).href;
}

/** The RGB of the 1280 × 720 frame's centre at `seconds`, decoded by FFmpeg from the downloaded file. */
function centreColour(ffmpeg, file, seconds) {
  const out = execFileSync(ffmpeg, ["-v", "error", "-i", file, "-ss", String(seconds), "-frames:v", "1",
    "-vf", "crop=2:2:639:359,scale=1:1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
  assert.equal(out.length, 3, `a frame at ${seconds}s must decode`);
  return [...out];
}

// Each conversation has its own studio and only the shown one is visible, so every query reads the visible one.
const visible = (selector) => `[...document.querySelectorAll('#pane ${selector}')].filter((el) => el.checkVisibility())`;
const STATUS = `${visible("[role=status]")}.map((el) => el.textContent).join('')`;
const ALERTS = `${visible("[role=alert]")}.map((el) => el.textContent).join(' | ')`;
const SEQUENCE = `${visible("ol li")}.map((li) => li.querySelector('[title]')?.getAttribute('title'))`;
const HAS_DOWNLOAD = `${visible("button")}.some((b) => b.textContent.startsWith('Download'))`;
const HAS_VIEW = (label) => `${visible("button")}.some((b) => b.textContent === ${JSON.stringify(label)})`;
const EMPTY_SHOWN = `${visible("p")}.some((p) => p.textContent.startsWith('Add images from this device to start a sequence.'))`;

/** Makes `conversation` the open one, as the sidebar does, and waits for Preview to follow it. */
async function openConversation(page, conversation) {
  await page.evaluate(`void window.root(${JSON.stringify(conversation)})`);
  await until(() => page.evaluate(`window.rootNow === ${JSON.stringify(conversation)}`), `${conversation} is open`);
}

async function setDuration(page, name, value) {
  await page.evaluate(`(() => { const box = document.querySelector('#pane input[aria-label="Duration in seconds for ${name}"]'); box.focus(); box.select(); })()`);
  await page.call("Input.insertText", { text: value });
}

test("[CREAO-08] the video studio imports local images, refuses unreadable files, reorders and times them, keeps its sequence across Preview tools, keeps one studio per conversation, stays out of the version picker, releases a deleted conversation's studio, cancels, stops a recording that is left, refuses a recording whose window stops drawing, and exports a real 720p video", { timeout: 240_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const ffmpeg = binary("ffmpeg");
  const ffprobe = binary("ffprobe");
  if (!ffmpeg || !ffprobe) return t.skip("Requires ffmpeg and ffprobe on PATH to make the images and decode the export");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-video-"));
  const downloads = path.join(dir, "downloads");
  const images = path.join(dir, "images");
  await mkdir(downloads);
  await mkdir(images);
  let browser;
  let bodyError;
  try {
    const red = path.join(images, "red.png");
    const blue = path.join(images, "blue.png");
    execFileSync(ffmpeg, ["-v", "error", "-f", "lavfi", "-i", "color=c=0xff0000:s=64x48", "-frames:v", "1", red]);
    execFileSync(ffmpeg, ["-v", "error", "-f", "lavfi", "-i", "color=c=0x0000ff:s=48x64", "-frames:v", "1", blue]);
    const broken = path.join(images, "broken.png");
    await writeFile(broken, "not an image");
    const notes = path.join(images, "notes.txt");
    await writeFile(notes, "plain text");

    const url = await buildPage(dir);
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(url);
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });

    // `/video` in conv-1: the studio opens empty, with nothing to preview or export.
    await until(() => page.evaluate(`typeof window.studio === "function"`), "the harness is ready");
    await page.evaluate(`void window.studio()`);
    await until(() => page.evaluate(`document.querySelector('#pane')?.textContent.includes('Add images from this device to start a sequence.')`),
      "the empty studio says how to start");
    assert.equal(await page.evaluate(`${visible("button")}.find((b) => b.textContent === 'Export video').disabled`), true);

    // The real file input takes the device files; unreadable ones are named and left out.
    const { root } = await page.call("DOM.getDocument");
    const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: "#pane input[type=file]" });
    await page.call("DOM.setFileInputFiles", { nodeId, files: [red, blue, broken, notes] });
    await until(async () => (await page.evaluate(SEQUENCE)).length === 2, "the two readable images join the sequence");
    assert.deepEqual(await page.evaluate(SEQUENCE), ["red.png", "blue.png"]);
    await until(async () => (await page.evaluate(ALERTS)).includes("Could not read these images: broken.png, notes.txt"),
      "the unreadable files are named");
    // The canvas really drew the first image, letterboxed.
    const pixel = (x, y) => page.evaluate(`[...document.querySelector('#pane canvas').getContext('2d').getImageData(${x}, ${y}, 1, 1).data].slice(0, 3)`);
    const [r, g, b] = await pixel(640, 360);
    assert.ok(r > 240 && g < 20 && b < 20, `the centre shows the red image, got ${[r, g, b]}`);
    assert.deepEqual(await pixel(10, 360), [27, 27, 25], "the 4:3 image is letterboxed with the Ink background");

    // A duration under 0.1 s blocks both actions until it is fixed.
    await setDuration(page, "red.png", "0");
    await until(async () => (await page.evaluate(ALERTS)).includes("Set each image's duration to at least 0.1 seconds."),
      "an invalid duration is reported");
    assert.equal(await page.evaluate(`${visible("button")}.find((b) => b.textContent === 'Export video').disabled`), true);
    await setDuration(page, "red.png", "1");
    await setDuration(page, "blue.png", "0.6");
    await clickButton(page, "#pane", "Move blue.png earlier");
    await until(async () => (await page.evaluate(SEQUENCE)).join() === "blue.png,red.png", "blue moves first");
    await until(() => page.evaluate(`document.querySelector('#pane')?.textContent.includes('1.6 s · 1280 × 720')`), "the total follows the edits");

    // Switching to a reply's artifact and back keeps the loaded sequence.
    await page.evaluate(`void window.version(0)`);
    await until(() => page.evaluate(`!!document.querySelector('#pane iframe[title="First page"]')`), "the first page is shown");
    assert.equal(await page.evaluate(`document.querySelector('#pane ol')?.checkVisibility() ?? false`), false);
    // The version picker lists the replies' artifacts only, and offers the later reply's page as newer.
    assert.deepEqual(await page.evaluate(`[...document.querySelectorAll('#pane select option')].map((o) => o.textContent)`),
      ["v1 · First page", "v2 · Second page"], "the studio is not a version");
    assert.equal(await page.evaluate(`document.querySelector('#pane').textContent.includes('A newer version is available')`), true);
    await page.evaluate(`void window.studio()`);
    await until(async () => (await page.evaluate(SEQUENCE)).join() === "blue.png,red.png", "the sequence survived the switch");
    // In the studio there is no version picker and no 'newer version' claim; the latest reply's page is offered.
    assert.equal(await page.evaluate(`!!document.querySelector('#pane select')`), false, "the studio shows no version picker");
    assert.equal(await page.evaluate(`document.querySelector('#pane').textContent.includes('A newer version is available')`), false);
    assert.equal(await page.evaluate(HAS_VIEW("View v2")), true);
    // A reply that arrives while the studio is open is offered from the studio.
    await page.evaluate(`void window.addReply('msg-3', 'Third page')`);
    await until(() => page.evaluate(HAS_VIEW("View v3")), "the new reply's page is offered");
    await clickButton(page, "#pane", "View v3");
    await until(() => page.evaluate(`!!document.querySelector('#pane iframe[title="Third page"]')`), "the third page is shown");
    await page.evaluate(`void window.studio()`);
    await until(async () => (await page.evaluate(SEQUENCE)).join() === "blue.png,red.png", "the studio is back");

    // Another conversation's /video opens that conversation's own, empty studio; this one's sequence waits for it.
    await openConversation(page, "conv-2");
    await page.evaluate(`void window.studio()`);
    await until(() => page.evaluate(EMPTY_SHOWN), "the other conversation's studio starts empty");
    assert.deepEqual(await page.evaluate(SEQUENCE), [], "the other conversation does not show this conversation's images");
    await openConversation(page, "conv-1");
    await until(async () => (await page.evaluate(SEQUENCE)).join() === "blue.png,red.png", "the sequence is back in its own conversation");

    // Cancel: Stop ends the encoding without a file.
    await clickButton(page, "#pane", "Export video");
    await until(async () => (await page.evaluate(STATUS)).startsWith("Encoding on this device"), "the export starts");
    await clickButton(page, "#pane", "Stop");
    await until(async () => (await page.evaluate(STATUS)).startsWith("Stopped."), "Stop is confirmed");
    assert.equal(await page.evaluate(HAS_DOWNLOAD), false);

    // Leaving the studio, here for another conversation, stops its recording instead of letting it run out of reach.
    await clickButton(page, "#pane", "Export video");
    await until(async () => (await page.evaluate(STATUS)).startsWith("Encoding on this device"), "the export starts");
    await openConversation(page, "conv-2");
    await until(() => page.evaluate(EMPTY_SHOWN), "the other conversation's studio is shown");
    assert.equal(await page.evaluate(STATUS), "", "the other conversation's studio is not recording");
    await openConversation(page, "conv-1");
    await until(async () => (await page.evaluate(STATUS)).startsWith("Stopped."), "the hidden recording was stopped");
    assert.equal(await page.evaluate(HAS_DOWNLOAD), false);

    // A recording whose window stops drawing is refused instead of saving a video with the wrong timing.
    await clickButton(page, "#pane", "Export video");
    await until(async () => (await page.evaluate(STATUS)).startsWith("Encoding on this device"), "the export starts again");
    await page.evaluate(`(() => { const end = performance.now() + 600; while (performance.now() < end) {} })()`);
    await until(async () => (await page.evaluate(ALERTS)).includes("stopped drawing"), "the stalled recording is refused");
    assert.equal(await page.evaluate(HAS_DOWNLOAD), false);

    // Export: a real file, 1280 × 720, blue first then red, about 1.6 s long.
    await clickButton(page, "#pane", "Export video");
    const label = await until(() => page.evaluate(`${visible("button")}.map((b) => b.textContent).find((text) => text.startsWith('Download '))`),
      "the encoded video is offered", 20_000);
    const name = label.slice("Download ".length);
    assert.match(name, /^blue\.(mp4|webm)$/);
    await clickButton(page, "#pane", label);
    await downloadedFile(downloads, name);
    const file = path.join(downloads, name);
    const [width, height] = execFileSync(ffprobe, ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height",
      "-of", "csv=p=0", file]).toString().trim().split(",").map(Number);
    assert.deepEqual([width, height], [1280, 720]);
    const times = execFileSync(ffprobe, ["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=best_effort_timestamp_time",
      "-of", "csv=p=0", file]).toString().trim().split("\n").map(Number).filter(Number.isFinite);
    const last = Math.max(...times);
    assert.ok(last > 1.2 && last < 2.4, `the video lasts about 1.6 s, its last frame is at ${last}s`);
    const first = centreColour(ffmpeg, file, 0.25);
    const second = centreColour(ffmpeg, file, 1.3);
    assert.ok(first[2] > 150 && first[0] < 100, `blue comes first, got ${first}`);
    assert.ok(second[0] > 150 && second[2] < 100, `red comes second, got ${second}`);

    // The finished export belongs to its conversation: another conversation's studio does not offer it.
    await openConversation(page, "conv-2");
    await until(() => page.evaluate(EMPTY_SHOWN), "the other conversation's studio is shown");
    assert.equal(await page.evaluate(HAS_DOWNLOAD), false, "the other conversation has no export to download");
    await openConversation(page, "conv-1");
    await until(() => page.evaluate(HAS_DOWNLOAD), "the export is still offered in its own conversation");

    // Removing an image edits the sequence and drops the stale export.
    await clickButton(page, "#pane", "Remove blue.png");
    await until(async () => (await page.evaluate(SEQUENCE)).join() === "red.png", "blue is removed");
    assert.equal(await page.evaluate(HAS_DOWNLOAD), false);

    // Deleting a conversation releases its studio: here conv-2, then conv-1 deleted from another client.
    assert.equal(await page.evaluate(`window.studioCount()`), 2);
    await page.evaluate(`void window.forget('conv-2')`);
    await until(async () => (await page.evaluate(`window.studioCount()`)) === 1, "the deleted conversation's studio is unmounted");
    await until(async () => (await page.evaluate(SEQUENCE)).join() === "red.png", "the open conversation keeps its studio");
    const imageUrl = await page.evaluate(`document.querySelector('#pane ol img').src`);
    assert.equal(await page.evaluate(`fetch(${JSON.stringify(imageUrl)}).then(() => 'read', () => 'gone')`), "read");
    await page.evaluate(`void window.reconcile(['conv-2'])`);
    await until(async () => (await page.evaluate(`window.studioCount()`)) === 0, "a conversation missing from the list loses its studio");
    assert.equal(await page.evaluate(`fetch(${JSON.stringify(imageUrl)}).then(() => 'read', () => 'gone')`), "gone",
      "the removed studio's image is released");
    assert.deepEqual(errors, []);
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
