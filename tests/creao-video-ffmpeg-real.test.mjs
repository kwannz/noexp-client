// CREAO-14: the video studio's MP4 export encoded by FFmpeg on the computer running noexp, for a window
// that cannot record its canvas (the desktop WebView). The first test sends real PNG frames to a real
// `server` process (temporary data directory) whose commands start the installed FFmpeg, or report the
// configured program missing. The second drives the built app in an isolated headless Chromium whose
// window has no MediaRecorder, as in the desktop WebView: `/video` opens the studio, the real file input
// takes real images, FFmpeg encodes them and the browser downloads the MP4 into a temporary folder, which
// FFmpeg decodes to check the order and durations. Where FFmpeg is not installed the tests say so.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, downloadedFile, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

const FFMPEG = ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"].find((file) => existsSync(file));
const FFPROBE = FFMPEG && path.join(path.dirname(FFMPEG), "ffprobe");
const NO_FFMPEG = "FFmpeg is not installed on this computer; install it to run this test";

const failureText = (res) => JSON.stringify(res.json);

/** A solid `width` × `height` PNG of `colour` (0xRRGGBB), written by FFmpeg. */
function solidPng(file, colour, width, height) {
  execFileSync(FFMPEG, ["-v", "error", "-f", "lavfi", "-i", `color=c=${colour}:s=${width}x${height}`, "-frames:v", "1", "-y", file]);
  return file;
}

/** The RGB of the centre of `file` at `seconds`, decoded by FFmpeg. */
function centreColour(file, seconds) {
  const out = execFileSync(FFMPEG, ["-v", "error", "-ss", String(seconds), "-i", file, "-frames:v", "1",
    "-vf", "crop=2:2:639:359,scale=1:1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
  assert.equal(out.length, 3, `a frame at ${seconds}s must decode`);
  return [...out];
}

function duration(file) {
  return Number(execFileSync(FFPROBE, ["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", file]).toString());
}

test("[CREAO-14] the server encodes real PNG frames with the installed FFmpeg, refuses frames it must not pass on, and reports a missing program", { timeout: 120_000 }, async (t) => {
  if (!FFMPEG) return t.skip(NO_FFMPEG);
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-video-ffmpeg-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  await writeFile(path.join(dir, "index.html"), "<!doctype html><title>Video</title>");
  const start = async (name, extraEnv) => {
    const server = await startServer({ binary: serverBinary().path, distDir: dir, dataDir: path.join(dir, name), extraEnv });
    deferCleanup(t, () => server.stop());
    const client = await connect(server, null);
    deferCleanup(t, () => client.close());
    return client;
  };
  const b64 = async (file) => (await readFile(file)).toString("base64");
  const green = await b64(solidPng(path.join(dir, "green.png"), "0x10c020", 1280, 720));
  const magenta = await b64(solidPng(path.join(dir, "magenta.png"), "0xd020c0", 1280, 720));
  const small = await b64(solidPng(path.join(dir, "small.png"), "0x10c020", 640, 360));

  const missing = await start("missing", { NOEXP_FFMPEG_BIN: path.join(dir, "no-such-ffmpeg") });
  const unavailable = await missing.commandRaw("check_video_encoder");
  assert.ok(unavailable.status >= 400 && failureText(unavailable).includes("VID-001"), failureText(unavailable));

  const real = await start("real", {});
  const info = await real.command("check_video_encoder");
  assert.equal(info.name, "ffmpeg");
  assert.ok(["libx264", "mpeg4"].includes(info.codec), info.codec);
  assert.deepEqual([info.maxImages, info.maxSeconds], [64, 300]);

  const id = await real.command("begin_video_export", { imageCount: 2, totalMillis: 1500 });
  const busy = await real.commandRaw("begin_video_export", { imageCount: 1, totalMillis: 500 });
  assert.ok(busy.status >= 400 && failureText(busy).includes("VID-005"), failureText(busy));
  for (const [name, png] of [["640 × 360", small], ["not base64", "%%%"], ["not a PNG", Buffer.from("GIF89a").toString("base64")]]) {
    const refused = await real.commandRaw("append_video_frame", { exportId: id, millis: 500, png });
    assert.ok(refused.status >= 400 && failureText(refused).includes("VID-004"), `${name}: ${failureText(refused)}`);
  }
  await real.command("append_video_frame", { exportId: id, millis: 500, png: green });
  const early = await real.commandRaw("finish_video_export", { exportId: id });
  assert.ok(early.status >= 400 && failureText(early).includes("VID-004"), failureText(early));
  await real.command("append_video_frame", { exportId: id, millis: 1000, png: magenta });
  const mp4 = path.join(dir, "out.mp4");
  await writeFile(mp4, Buffer.from(await real.command("finish_video_export", { exportId: id }), "base64"));
  assert.ok(Math.abs(duration(mp4) - 1.5) < 0.1, `about 1.5 s, got ${duration(mp4)}`);
  const [r1, g1] = centreColour(mp4, 0.2);
  const [r2, g2] = centreColour(mp4, 1.1);
  assert.ok(g1 > 150 && r1 < 80, `green first, got ${r1},${g1}`);
  assert.ok(r2 > 150 && g2 < 80, `magenta second, got ${r2},${g2}`);
  assert.equal(await real.command("cancel_video_export", { exportId: id }), false, "a finished export is gone");
});

test("[CREAO-14] in a window that cannot record, /video exports with FFmpeg: the MP4 keeps the order and durations, Stop makes no file, and a missing FFmpeg turns export off with the reason", { timeout: 300_000 }, async (t) => {
  if (!FFMPEG) return t.skip(NO_FFMPEG);
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-video-ffmpeg-ui-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  const downloads = path.join(dir, "downloads");
  await mkdir(downloads);
  const red = solidPng(path.join(dir, "red.png"), "0xff0000", 64, 48);
  const blue = solidPng(path.join(dir, "blue.png"), "0x0000ff", 48, 64);

  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());

  const open = async (name, extraEnv) => {
    const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, name), extraEnv });
    deferCleanup(t, () => server.stop());
    const client = await connect(server, null);
    deferCleanup(t, () => client.close());
    const chat = await client.command("create_conversation", { title: "Storyboard chat" });
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
    // The desktop WebView has no MediaRecorder; this window is made the same.
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en"); delete window.MediaRecorder;' });
    await page.call("Page.navigate", { url: server.baseUrl });
    const js = (expression) => page.evaluate(expression);
    await selectHistoryItem(page, "Storyboard chat");
    await until(() => js(`!!document.querySelector(".workspace-composer textarea")`), "The composer is ready");
    await js(`document.querySelector('.workspace-composer textarea').focus()`);
    await page.call("Input.insertText", { text: "/video" });
    for (const type of ["rawKeyDown", "keyUp"]) {
      await page.call("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    }
    await until(() => js(`[...document.querySelectorAll("h2")].some((h) => h.textContent === "Video studio")`), "/video opens the studio");
    return { page, js, errors, client, chat };
  };
  const pane = `[...document.querySelectorAll("h2")].find((h) => h.textContent === "Video studio").closest("section")`;
  const text = (js) => js(`${pane}.textContent`);
  const button = (label) => `[...${pane}.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(label)})`;
  const status = (js) => js(`${pane}.querySelector('[role=status]').textContent`);
  const hasDownload = (js) => js(`[...${pane}.querySelectorAll("button")].some((b) => b.textContent.startsWith("Download "))`);
  const addImages = async (page, files) => {
    const { root } = await page.call("DOM.getDocument", { depth: -1, pierce: true });
    const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: 'input[type=file][aria-label="Add images"]' });
    await page.call("DOM.setFileInputFiles", { nodeId, files });
  };
  const setDuration = async (page, js, name, value) => {
    await js(`(() => { const box = document.querySelector('input[aria-label="Duration in seconds for ${name}"]'); box.focus(); box.select(); })()`);
    await page.call("Input.insertText", { text: value });
  };

  // No FFmpeg: the studio says the window cannot record, shows why FFmpeg is unavailable, and export is off.
  {
    const { page, js, errors } = await open("missing", { NOEXP_FFMPEG_BIN: path.join(dir, "no-such-ffmpeg") });
    await until(async () => (await text(js)).includes("This window cannot record video, so export is off."), "The missing encoder is reported");
    const alert = await js(`${pane}.querySelector('[role=alert]').textContent`);
    assert.ok(alert.includes("The video could not be encoded with FFmpeg.") && alert.includes("no-such-ffmpeg"), alert);
    await addImages(page, [red]);
    await until(() => js(`${pane}.querySelectorAll("ol li").length === 1`), "the image joins the sequence");
    assert.equal(await js(`${button("Export video")}.disabled`), true);
    assert.equal(await js(`${button("Play preview")}.disabled`), false, "the sequence can still be previewed");
    assert.deepEqual(errors, []);
  }

  const { page, js, errors, client, chat } = await open("real", {});
  await until(async () => (await text(js)).includes("This window cannot record video, so ffmpeg ("), "FFmpeg is named");
  assert.equal(await js(`${button("Export video")}.disabled`), true, "nothing to export before images are added");
  await addImages(page, [red, blue]);
  await until(() => js(`${pane}.querySelectorAll("ol li").length === 2`), "both images join the sequence");
  await setDuration(page, js, "red.png", "1");
  await setDuration(page, js, "blue.png", "0.6");
  await clickButton(page, "body", "Move blue.png earlier");
  await until(async () => (await text(js)).includes("1.6 s · 1280 × 720"), "the total follows the edits");

  // Stop during a long FFmpeg export makes no file and the studio can export again.
  await setDuration(page, js, "red.png", "290");
  await clickButton(page, "body", "Export video");
  await until(async () => (await status(js)).startsWith("Encoding with FFmpeg"), "the FFmpeg export starts");
  await clickButton(page, "body", "Stop");
  await until(async () => (await status(js)).startsWith("Stopped."), "Stop is confirmed", 30_000);
  assert.equal(await hasDownload(js), false);
  assert.deepEqual(await readdir(downloads), []);

  // Success: a real MP4, 1280 × 720, blue for 0.6 s then red for 1 s.
  await setDuration(page, js, "red.png", "1");
  await clickButton(page, "body", "Export video");
  const label = await until(() => js(`[...${pane}.querySelectorAll("button")].map((b) => b.textContent).find((t) => t.startsWith("Download "))`),
    "the encoded MP4 is offered", 60_000);
  assert.equal(label, "Download blue.mp4");
  await clickButton(page, "body", label);
  await downloadedFile(downloads, "blue.mp4");
  const file = path.join(downloads, "blue.mp4");
  const size = execFileSync(FFPROBE, ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0", file])
    .toString().trim();
  assert.equal(size, "1280,720");
  assert.ok(Math.abs(duration(file) - 1.6) < 0.1, `about 1.6 s, got ${duration(file)}`);
  const first = centreColour(file, 0.3);
  const second = centreColour(file, 1.2);
  assert.ok(first[2] > 150 && first[0] < 100, `blue comes first, got ${first}`);
  assert.ok(second[0] > 150 && second[2] < 100, `red comes second, got ${second}`);
  // The letterbox is the Ink background, as in the window's own preview.
  const letterbox = execFileSync(FFMPEG, ["-v", "error", "-ss", "0.3", "-i", file, "-frames:v", "1", "-vf", "crop=2:2:20:359,scale=1:1",
    "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
  assert.ok([...letterbox].every((v) => v < 50), `dark letterbox, got ${[...letterbox]}`);

  const tree = await client.command("get_conversation_tree", { conversationId: chat.id });
  assert.equal(Object.keys(tree.nodes).length, 0, "the studio never sends a message");
  assert.deepEqual(errors, []);
});
