// CREAO-09: Preview's narration tool renders a reply with this computer's own speech engine. The first
// test drives the real script module in Node; the second runs a real `server` process (temporary data
// directory, real SQLite) whose commands start the real engine; the third drives the built app in an
// isolated headless Chromium from a real gateway reply to a played and downloaded WAV. The engine runs
// for real: on a platform without one, the tests check the reported reason instead.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { plainTurn } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, downloadedFile, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("creao-narration");
const ENGINE = process.platform === "darwin" ? "/usr/bin/say"
  : ["/usr/bin/espeak-ng", "/usr/local/bin/espeak-ng", "/usr/bin/espeak", "/usr/local/bin/espeak"].find(existsSync);
const REPLY = [
  "## Launch notes",
  "",
  "The **release** ships on *Friday* — see [the plan](https://example.invalid/plan).",
  "",
  "```js",
  "console.log('not read aloud');",
  "```",
  "",
  "- Check the `build` first",
  "- Then [[announce]] it",
].join("\n");
const SCRIPT = "Launch notes\n\nThe release ships on Friday — see the plan.\n\nCheck the build first\nThen [announce] it";

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

/** The 16-bit samples of a WAV's `data` chunk. */
function pcmSamples(wav) {
  assert.equal(wav.subarray(0, 4).toString("latin1"), "RIFF");
  assert.equal(wav.subarray(8, 12).toString("latin1"), "WAVE");
  for (let at = 12; at + 8 <= wav.length;) {
    const size = wav.readUInt32LE(at + 4);
    if (wav.subarray(at, at + 4).toString("latin1") === "data") {
      const data = wav.subarray(at + 8, at + 8 + size);
      return Array.from({ length: data.length >> 1 }, (_, i) => data.readInt16LE(i * 2));
    }
    at += 8 + size + (size & 1);
  }
  assert.fail("the WAV has no data chunk");
}

const audible = (wav) => pcmSamples(wav).some((sample) => Math.abs(sample) > 1000);

test("[CREAO-09] a reply becomes a plain script and the engine's base64 answer a WAV blob", async () => {
  const { narrationScript, narrationLength, wavFromBase64 } = await bundleAndImport(OUT_DIR, "src/features/preview/narration.ts", "narration.mjs");
  assert.equal(narrationScript(REPLY), SCRIPT);
  assert.equal(narrationScript("| Step | Owner |\n| --- | --- |\n| Ship | Ana |"), "Step, Owner\n\nShip, Ana");
  assert.equal(narrationLength("  九九 \n"), 2, "code points of the trimmed script, as the engine counts");
  const blob = wavFromBase64(Buffer.from([0, 1, 254, 255]).toString("base64"));
  assert.equal(blob.type, "audio/wav");
  assert.deepEqual([...new Uint8Array(await blob.arrayBuffer())], [0, 1, 254, 255]);
});

test("[CREAO-09] the server's narration commands run the real speech engine and refuse what it must not read", { timeout: 120_000 }, async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-narration-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  await writeFile(path.join(dir, "index.html"), "<!doctype html><title>Narration</title>");
  const start = async (name, extraEnv) => {
    const server = await startServer({ binary: serverBinary().path, distDir: dir, dataDir: path.join(dir, name), extraEnv });
    deferCleanup(t, () => server.stop());
    return connect(server, null);
  };
  const client = await start("appdata");
  deferCleanup(t, () => client.close());

  const engine = await client.commandRaw("check_narration_engine");
  if (!ENGINE) {
    assert.ok(engine.status >= 400 && /SPK-00[23]/.test(JSON.stringify(engine.json)), JSON.stringify(engine.json));
    return;
  }
  assert.equal(engine.status, 200, JSON.stringify(engine.json));
  assert.deepEqual(engine.json, { name: path.basename(ENGINE), maxChars: 1200 });

  const rendered = await client.command("render_narration", { text: "The meeting starts at ten." });
  assert.ok(audible(Buffer.from(rendered, "base64")), "the engine's WAV holds audible speech");

  for (const text of ["", "  ", "x".repeat(1201), "[[rate 500]] fast"]) {
    const refused = await client.commandRaw("render_narration", { text });
    assert.ok(refused.status >= 400 && JSON.stringify(refused.json).includes("SPK-004"), `${text.slice(0, 20)}: ${JSON.stringify(refused.json)}`);
  }

  // An engine configured at a path that does not exist is reported, never replaced by another one.
  const misconfigured = await start("misconfigured", { NOEXP_SPEECH_BIN: path.join(dir, "no-such-engine") });
  deferCleanup(t, () => misconfigured.close());
  for (const [cmd, args] of [["check_narration_engine", undefined], ["render_narration", { text: "Hello." }]]) {
    const failed = await misconfigured.commandRaw(cmd, args);
    assert.ok(failed.status >= 400 && JSON.stringify(failed.json).includes("SPK-001"), JSON.stringify(failed.json));
  }
});

test("[CREAO-09] a reply is narrated in Preview: the script, limits, playback and WAV download in the running app", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  if (!ENGINE) return t.skip("Requires a local speech engine (macOS say, or espeak-ng / espeak on Linux)");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-narration-ui-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  const gateway = await createGateway();
  deferCleanup(t, () => gateway.close());
  const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  deferCleanup(t, () => server.stop());
  const client = await connect(server, gateway.baseUrl);
  deferCleanup(t, () => client.close());
  const chat = await client.command("create_conversation", { title: "Narration chat", activeModel: BENCH_MODEL });
  const turn = await plainTurn({ client, gateway }, chat.id, "creao09-reply", "launch notes", REPLY);
  assert.equal(turn.timedOut, false, "the real turn finishes");

  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  const downloads = path.join(dir, "downloads");
  await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const SCRIPT_BOX = 'textarea[aria-describedby="narration-script-help"]';
  const setScript = (text) => js(`(() => {
    const box = document.querySelector(${JSON.stringify(SCRIPT_BOX)});
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(box, ${JSON.stringify(text)});
    box.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
  const renderButton = `[...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Render audio")`;

  await selectHistoryItem(page, "Narration chat");
  await until(() => js(`document.querySelector("main")?.textContent.includes("Launch notes")`), "The reply is shown");
  // The reply's actions show on hover or focus; focusing one reveals the narration action.
  const reply = `article[data-message-id="${turn.assistantMessageId}"]`;
  await until(() => js(`(() => { const b = document.querySelector('${reply} button[aria-label="Narrate this reply"]');
    if (!b) return false; b.focus(); return true; })()`), "The reply offers narration");
  await clickButton(page, reply, "Narrate this reply");
  await until(() => js(`document.querySelector(${JSON.stringify(SCRIPT_BOX)})?.value === ${JSON.stringify(SCRIPT)}`),
    "Preview opens the narration tool with the reply as a plain script");
  await until(() => js(`document.body.textContent.includes("speech engine (${path.basename(ENGINE)})")`), "The engine is named");

  // Empty and over-long scripts cannot be rendered, and say why.
  await setScript("   ");
  await until(() => js(`document.body.textContent.includes("The script is empty.") && ${renderButton}.disabled`), "An empty script is refused");
  await setScript("x".repeat(1201));
  await until(() => js(`document.body.textContent.includes("1201 / 1200 characters") && document.body.textContent.includes("Shorten the script to 1200 characters or fewer.") && ${renderButton}.disabled`),
    "An over-long script is refused");

  await setScript("Quarterly review.\nThe launch moves to Friday.");
  await clickButton(page, "body", "Render audio");
  const duration = await until(() => js(`(() => {
    const audio = document.querySelector('audio[aria-label="Narration audio"]');
    return audio && audio.src.startsWith("blob:") && audio.readyState >= 1 && audio.duration > 0.5 ? audio.duration : null;
  })()`), "The rendered WAV loads in the player", 60_000);
  assert.ok(duration < 30, `duration ${duration}`);
  await clickButton(page, "body", "Download WAV");
  assert.ok(audible(await downloadedFile(downloads, "Quarterly-review.wav")), "the downloaded WAV holds audible speech");

  // A script the engine refuses is reported, and the earlier audio does not stay as if it were this script's.
  await setScript("Typed by hand [[rate 500]]");
  await clickButton(page, "body", "Render audio");
  await until(() => js(`[...document.querySelectorAll('[role="alert"]')].some((el) => el.textContent.includes("Narration could not be rendered on this computer.") && el.textContent.includes("which the speech engine reads as commands"))`),
    "The refused script is reported");
  assert.equal(await js(`document.querySelector('audio[aria-label="Narration audio"]')`), null);
  assert.deepEqual(errors, []);
});
