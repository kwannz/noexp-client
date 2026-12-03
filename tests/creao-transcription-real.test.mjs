// CREAO-15: Preview's offline transcription tool. The first test runs the real WAV encoder and the
// `/transcribe` command in Node; the second runs a real `server` process (temporary data directory, real
// SQLite) whose commands look for whisper.cpp and start the configured program; the third drives the
// built app in an isolated headless Chromium, which decodes real audio files with its own decoder and
// sends them to that server. whisper.cpp itself is not installed here, so the programs configured are
// real system programs (/usr/bin/false and /usr/bin/true) whose failures the app must report; the
// recognition itself is covered by the ignored Rust test that needs an installed whisper.cpp and model.
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("creao-transcription");

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

/** A 16-bit PCM WAV of a 440 Hz tone: `seconds` long at `rate` with `channels` channels. */
function toneWav(seconds, rate, channels) {
  const frames = Math.round(seconds * rate);
  const data = Buffer.alloc(frames * channels * 2);
  for (let i = 0; i < frames; i += 1) {
    const sample = Math.round(Math.sin((2 * Math.PI * 440 * i) / rate) * 12_000);
    for (let c = 0; c < channels; c += 1) data.writeInt16LE(sample, (i * channels + c) * 2);
  }
  const head = Buffer.alloc(44);
  head.write("RIFF", 0, "latin1");
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8, "latin1");
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(channels, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate * channels * 2, 28);
  head.writeUInt16LE(channels * 2, 32);
  head.writeUInt16LE(16, 34);
  head.write("data", 36, "latin1");
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}

const failureText = (res) => JSON.stringify(res.json);

test("[CREAO-15] the encoder writes 16 kHz mono 16-bit PCM and /transcribe opens the conversation's transcription tool", async () => {
  const [{ speechWavBase64, transcriptionStudioArtifact }, commands] = await Promise.all([
    bundleAndImport(OUT_DIR, "src/features/preview/transcription.ts", "transcription.mjs"),
    bundleAndImport(OUT_DIR, "src/features/chat/composerCommands.ts", "commands.mjs"),
  ]);
  const wav = Buffer.from(speechWavBase64(new Float32Array([0, 0.5, -0.5, 1, -1, 2, -2])), "base64");
  assert.equal(wav.subarray(0, 4).toString("latin1"), "RIFF");
  assert.equal(wav.readUInt32LE(4), wav.length - 8);
  assert.equal(wav.subarray(8, 16).toString("latin1"), "WAVEfmt ");
  assert.deepEqual([wav.readUInt16LE(20), wav.readUInt16LE(22), wav.readUInt32LE(24), wav.readUInt32LE(28), wav.readUInt16LE(32), wav.readUInt16LE(34)],
    [1, 1, 16_000, 32_000, 2, 16], "PCM, mono, 16 kHz, 16-bit");
  assert.equal(wav.subarray(36, 40).toString("latin1"), "data");
  assert.equal(wav.readUInt32LE(40), 14);
  const samples = Array.from({ length: 7 }, (_, i) => wav.readInt16LE(44 + i * 2));
  assert.deepEqual(samples, [0, 16384, -16384, 32767, -32768, 32767, -32768], "samples are scaled and clipped");

  const artifact = transcriptionStudioArtifact("conv-1", "Offline transcription");
  assert.deepEqual(artifact, { id: "local-transcription", conversationId: "conv-1", title: "Offline transcription",
    language: "transcription", code: "", localTool: true });

  let opened = 0;
  const list = commands.composerCommands({ onOpenTranscription: () => { opened += 1; } });
  const found = commands.findDraftCommand("Notes\n/transcribe ", list);
  assert.equal(found.command.name, "/transcribe");
  assert.equal(found.remainingDraft, "Notes\n");
  found.command.run();
  assert.equal(opened, 1);
  assert.equal(commands.composerCommands({}).find((item) => item.name === "/transcribe").run, undefined,
    "without a conversation the command is listed but cannot run");
});

test("[CREAO-15] the server reports a missing program or model and the configured program's failure, and refuses audio it must not pass on", { timeout: 120_000 }, async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-transcription-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  await writeFile(path.join(dir, "index.html"), "<!doctype html><title>Transcription</title>");
  const model = path.join(dir, "ggml-test.bin");
  await writeFile(model, "model bytes");
  const start = async (name, extraEnv) => {
    const server = await startServer({ binary: serverBinary().path, distDir: dir, dataDir: path.join(dir, name), extraEnv });
    deferCleanup(t, () => server.stop());
    const client = await connect(server, null);
    deferCleanup(t, () => client.close());
    return client;
  };
  const { speechWavBase64 } = await bundleAndImport(OUT_DIR, "src/features/preview/transcription.ts", "transcription.mjs");
  const second = speechWavBase64(Float32Array.from({ length: 16_000 }, (_, i) => Math.sin(i / 6) * 0.4));

  const missing = await start("missing", { NOEXP_WHISPER_BIN: path.join(dir, "no-such-whisper-cli"), NOEXP_WHISPER_MODEL: model });
  for (const [cmd, args] of [["check_transcription_engine", undefined], ["transcribe_audio", { wav: second }]]) {
    const failed = await missing.commandRaw(cmd, args);
    assert.ok(failed.status >= 400 && failureText(failed).includes("STT-001"), failureText(failed));
  }
  const noModel = await start("no-model", { NOEXP_WHISPER_BIN: "/usr/bin/false", NOEXP_WHISPER_MODEL: "" });
  const unset = await noModel.commandRaw("check_transcription_engine");
  assert.ok(unset.status >= 400 && failureText(unset).includes("STT-003"), failureText(unset));

  const failing = await start("failing", { NOEXP_WHISPER_BIN: "/usr/bin/false", NOEXP_WHISPER_MODEL: model });
  assert.deepEqual(await failing.command("check_transcription_engine"), { name: "false", model: "ggml-test.bin", maxSeconds: 40 });
  const exited = await failing.commandRaw("transcribe_audio", { wav: second });
  assert.ok(exited.status >= 400 && failureText(exited).includes("STT-006") && failureText(exited).includes("/usr/bin/false exited"), failureText(exited));
  const longest = speechWavBase64(new Float32Array(41 * 16_000));
  const cases = [["not base64", "%%%"], ["not a WAV", Buffer.from("ID3 tag").toString("base64")],
    ["44.1 kHz stereo", toneWav(1, 44_100, 2).toString("base64")], ["41 seconds", longest]];
  for (const [name, wav] of cases) {
    const refused = await failing.commandRaw("transcribe_audio", { wav });
    assert.ok(refused.status >= 400 && failureText(refused).includes("STT-004"), `${name}: ${failureText(refused)}`);
  }

  const silent = await start("silent", { NOEXP_WHISPER_BIN: "/usr/bin/true", NOEXP_WHISPER_MODEL: model });
  const none = await silent.commandRaw("transcribe_audio", { wav: second });
  assert.ok(none.status >= 400 && failureText(none).includes("STT-007"), failureText(none));
});

test("[CREAO-15] /transcribe in the running app opens the tool, decodes real audio files in the window, reports refusals and the program's failure, and says when there is no engine", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-transcription-ui-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  const model = path.join(dir, "ggml-test.bin");
  await writeFile(model, "model bytes");
  const tone = path.join(dir, "memo.wav");
  await writeFile(tone, toneWav(2, 44_100, 2));
  const long = path.join(dir, "lecture.wav");
  await writeFile(long, toneWav(41, 8_000, 1));
  const notAudio = path.join(dir, "notes.mp3");
  await writeFile(notAudio, "plain text, not audio");

  const browser = await startTestChromium(executable, path.join(dir, "chromium"));
  deferCleanup(t, () => browser.stop());

  const open = async (name, extraEnv) => {
    const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, name), extraEnv });
    deferCleanup(t, () => server.stop());
    const client = await connect(server, null);
    deferCleanup(t, () => client.close());
    const chat = await client.command("create_conversation", { title: "Voice memo chat" });
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl });
    const js = (expression) => page.evaluate(expression);
    await selectHistoryItem(page, "Voice memo chat");
    await until(() => js(`!!document.querySelector(".workspace-composer textarea")`), "The composer is ready");
    await js(`document.querySelector('.workspace-composer textarea').focus()`);
    await page.call("Input.insertText", { text: "/transcribe" });
    for (const type of ["rawKeyDown", "keyUp"]) {
      await page.call("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    }
    await until(() => js(`[...document.querySelectorAll("h2")].some((h) => h.textContent === "Offline transcription")`),
      "/transcribe opens the transcription tool in Preview");
    assert.equal(await js(`document.querySelector('.workspace-composer textarea').value`), "", "the command is not left in the draft");
    return { page, js, errors, client, chat };
  };
  const pane = `[...document.querySelectorAll("h2")].find((h) => h.textContent === "Offline transcription").parentElement`;
  const alerts = (js) => js(`[...${pane}.querySelectorAll('[role="alert"]')].map((el) => el.textContent).join(" | ")`);
  const button = (label) => `[...${pane}.querySelectorAll("button")].find((b) => b.textContent.trim() === ${JSON.stringify(label)})`;
  const choose = async (page, file) => {
    const { root } = await page.call("DOM.getDocument", { depth: -1, pierce: true });
    const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: 'input[type=file][aria-label="Choose audio file"]' });
    await page.call("DOM.setFileInputFiles", { nodeId, files: [file] });
  };

  // A configured program that does not exist: the tool says why and nothing can be chosen or sent.
  {
    const { js, errors } = await open("missing", { NOEXP_WHISPER_BIN: path.join(dir, "no-such-whisper-cli"), NOEXP_WHISPER_MODEL: model });
    await until(() => js(`${pane}.textContent.includes("Offline transcription is not available on this computer.")`), "The missing engine is reported");
    const reason = await alerts(js);
    assert.ok(reason.includes("The audio could not be transcribed on this computer.") && reason.includes("no-such-whisper-cli"), reason);
    assert.equal(await js(`${button("Choose audio file")}.disabled && ${button("Transcribe")}.disabled`), true);
    assert.deepEqual(errors, []);
  }

  // A configured program that fails: the window's own decoder turns real files into the WAV the server
  // accepts, and every refusal or failure is shown in words.
  const { page, js, errors, client, chat } = await open("failing", { NOEXP_WHISPER_BIN: "/usr/bin/false", NOEXP_WHISPER_MODEL: model });
  await until(() => js(`${pane}.textContent.includes("Transcribed on this computer by false with the model ggml-test.bin")`), "The engine and model are named");
  assert.equal(await js(`${button("Transcribe")}.disabled`), true, "nothing to transcribe before a file is chosen");
  assert.ok(await js(`${pane}.textContent.includes("No audio file chosen.")`));

  await choose(page, tone);
  await until(() => js(`${pane}.textContent.includes("memo.wav")`), "The chosen file is named");
  await clickButton(page, "body", "Transcribe");
  await until(async () => (await alerts(js)).includes("/usr/bin/false exited"), "The program's failure reaches the window", 30_000);
  assert.ok((await alerts(js)).includes("The audio could not be transcribed on this computer."));
  assert.equal(await js(`${button("Transcribe")}.disabled`), false, "the tool can run again");

  await choose(page, long);
  await clickButton(page, "body", "Transcribe");
  await until(async () => (await alerts(js)).includes("The audio is longer than 40 seconds. Trim it and try again."), "A long clip is refused in the window");

  await choose(page, notAudio);
  await clickButton(page, "body", "Transcribe");
  await until(async () => (await alerts(js)).includes("This window cannot decode the audio file."), "A file that is not audio is refused");

  // Nothing was sent to the conversation.
  const tree = await client.command("get_conversation_tree", { conversationId: chat.id });
  assert.equal(Object.keys(tree.nodes).length, 0, "the tool never sends a message");
  assert.deepEqual(errors, []);
});
