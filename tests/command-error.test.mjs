import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { checkErrorSwallowingAndPlaceholders } from "../scripts/check.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");
const outDir = scratchDir("command-error");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return importBuiltFile(path.join(outDir, outFileName));
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[FE-STATE-05] a desktop-shaped rejection becomes a CommandError that renders its localized coded message", async () => {
  const errors = await loadTsModule("src/core/errors/index.ts", "command-error-errors.mjs");
  const i18n = await loadTsModule("src/core/i18n/index.ts", "command-error-i18n.mjs");
  const t = i18n.createTranslator("en");

  // What Tauri's `invoke` rejects with on the desktop shell: the backend's serialized AppError,
  // a plain object, which `String()` turns into "[object Object]".
  const rejection = {
    code: "STO-404",
    class: "user_fixable",
    message: "Conversation conv-1 not found",
    detail: "Conversation conv-1 not found",
    causes: [],
    runId: null,
    sourceFile: "crates/store/src/conversations.rs",
    sourceLine: 88,
    modulePath: "store::conversations",
  };
  assert.equal(String(rejection), "[object Object]");

  const err = errors.toCommandError(rejection);
  assert.ok(err instanceof Error, "the command path rejects with an Error on both shells");
  assert.ok(err instanceof errors.CommandError);
  assert.equal(err.name, "CommandError");
  assert.equal(err.code, "STO-404");
  assert.equal(err.class, "user_fixable");
  assert.equal(err.sourceFile, "crates/store/src/conversations.rs");
  assert.equal(err.sourceLine, 88);
  assert.equal(err.httpStatus, null);
  assert.ok(!String(err).includes("[object Object]"), String(err));
  assert.equal(String(err), "CommandError: Conversation conv-1 not found");
  assert.equal(errors.toCommandError(err), err, "an already converted error passes through unchanged");

  const view = errors.describeAppError(err, t);
  assert.equal(view.code, "STO-404");
  assert.equal(view.summary, t("error.stoNotFound.summary"));
  assert.equal(view.nextStep, t("error.stoNotFound.next"));
  assert.notEqual(view.summary, "error.stoNotFound.summary", "the summary is real copy, not the key");
  assert.equal(view.detail, "Conversation conv-1 not found");
  assert.equal(
    errors.describeErrorSummary(err, t),
    t("error.withDetail", { summary: t("error.stoNotFound.summary"), detail: "Conversation conv-1 not found" }),
  );
  assert.equal(errors.describeErrorSummary(null, t), null);

  // A detail-only payload (no message) still converts to its coded, localized explanation.
  const detailOnly = errors.toCommandError({ code: "SSH-033", class: "transient", detail: "remote may still run" });
  assert.equal(detailOnly.message, "remote may still run");
  assert.equal(errors.describeAppError(detailOnly, t).summary, t("error.sshRemoteMayRun.summary"));

  // A transport failure without a code (an IPC string) keeps its text and stays a frontend error.
  const ipcFailure = errors.toCommandError("IPC channel closed");
  assert.ok(ipcFailure instanceof errors.CommandError);
  assert.equal(ipcFailure.message, "IPC channel closed");
  assert.equal(ipcFailure.code, "UI-001");
});

test("[FE-STATE-05] a LocalizedError shows its own text; an unexpected exception keeps the generic copy", async () => {
  const errors = await loadTsModule("src/core/errors/index.ts", "command-error-errors.mjs");
  const i18n = await loadTsModule("src/core/i18n/index.ts", "command-error-i18n.mjs");
  const t = i18n.createTranslator("en");
  const own = errors.describeAppError(new errors.LocalizedError(t("files.createConversation")), t);
  assert.equal(own.summary, t("files.createConversation"));
  assert.equal(own.nextStep, t("error.generic.next"));
  assert.equal(errors.describeAppError(new TypeError("x is undefined"), t).summary, t("error.generic.summary"));
});

test("[FE-STATE-05] check rejects turning a caught error into text by hand anywhere in src/", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-error-stringify-"));
  try {
    await mkdir(path.join(tmp, "src", "app"), { recursive: true });
    await writeFile(
      path.join(tmp, "src", "app", "failures.ts"),
      [
        `export async function run(ipc: any, setError: any, describeAppError: any, t: any) {`,
        `  try { await ipc.a(); } catch (err) { setError(String(err)); }`,
        `  try { await ipc.b(); } catch (failure) { setError(\`failed: \${failure}\`); }`,
        `  await ipc.c().catch((problem: unknown) => setError(String(problem)));`,
        `  try { await ipc.d(); } catch (error) { setError(error.toString()); }`,
        `  try { await ipc.e(); } catch (e) { setError(e instanceof Error ? e.message : String(e)); }`,
        `  try { await ipc.f(); } catch (err) { setError(err); }`,
        `  try { await ipc.g(); } catch (err) { setError(describeAppError(err, t).summary); }`,
        `  try { await ipc.h(); } catch (err) { setError(\`failed: \${(err as Error).message}\`); }`,
        `  const count = 3;`,
        `  // String(err) in a comment is not code`,
        `  const doc = "String(err)";`,
        `  return [String(count), \`\${count}\`, doc];`,
        `}`,
      ].join("\n"),
    );
    const swallow = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.deepEqual(
      swallow.findings.filter((f) => f.message.includes("turned into text by hand")).map((f) => `${f.file}:${f.line}`),
      ["src/app/failures.ts:2", "src/app/failures.ts:3", "src/app/failures.ts:4", "src/app/failures.ts:5",
        "src/app/failures.ts:6"],
      "String(err), `${err}` and err.toString() on caught errors are flagged; keeping, describing, reading a field, comments and strings are not",
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (err) => err.code === 1 && /turned into text by hand/.test(err.stdout),
      "a reintroduced String(err) must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[FE-STATE-05] an inline coded error keeps the backend's own reason next to the app's copy for its code", async () => {
  const errors = await loadTsModule("src/core/errors/index.ts", "command-error-errors.mjs");
  const i18n = await loadTsModule("src/core/i18n/index.ts", "command-error-i18n.mjs");
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = i18n.createTranslator(locale);
    // What the backend's AppError::InvalidInput serializes to: APP-400 has general copy, the reason is in the detail.
    const rejection = errors.toCommandError({
      code: "APP-400",
      class: "user_fixable",
      message: "Invalid input: Missing workspace parent",
      detail: "Missing workspace parent",
      causes: [],
    });
    const view = errors.describeAppError(rejection, t);
    assert.equal(view.summary, t("error.input.summary"));
    assert.equal(view.detail, "Missing workspace parent");
    const inline = errors.describeErrorSummary(rejection, t);
    assert.equal(inline, t("error.withDetail", { summary: t("error.input.summary"), detail: "Missing workspace parent" }));
    assert.ok(inline.includes(t("error.input.summary")) && inline.includes("Missing workspace parent"), inline);
    assert.notEqual(t("error.withDetail", { summary: "a", detail: "b" }), "error.withDetail", "the joining copy exists");
  }
  const t = i18n.createTranslator("en");
  // No dedicated copy: the summary already is the backend's message, so nothing is repeated.
  const uncovered = errors.toCommandError({ code: "GIT-007", class: "transient", message: "git diff failed: bad object", detail: "git diff failed: bad object", causes: [] });
  assert.equal(errors.describeAppError(uncovered, t).detail, null);
  assert.equal(errors.describeErrorSummary(uncovered, t), "git diff failed: bad object");
  // A frontend exception has no backend reason to add.
  assert.equal(errors.describeAppError(new TypeError("x is undefined"), t).detail, null);
  assert.equal(errors.describeErrorSummary(new errors.LocalizedError("Create a conversation first"), t), "Create a conversation first");
});

test("[FE-STATE-05] a desktop update failure shows the update copy for its code and keeps its reason", async () => {
  const errors = await loadTsModule("src/core/errors/index.ts", "command-error-errors.mjs");
  const i18n = await loadTsModule("src/core/i18n/index.ts", "command-error-i18n.mjs");
  // What `desktop_install_update` rejects with: the serialized AppError (crates/desktop/src/desktop_update.rs).
  const signature = {
    code: "UPD-013",
    class: "transient",
    message: "[UPD-013] signature verification failed",
    detail: "signature verification failed",
    causes: [],
    runId: null,
    sourceFile: "crates/desktop/src/desktop_update.rs",
    sourceLine: 330,
    modulePath: null,
  };
  const stale = { ...signature, code: "UPD-012", class: "user_fixable", message: "[UPD-012] Check for this update again before installing it.", detail: "Check for this update again before installing it." };
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = i18n.createTranslator(locale);
    const view = errors.describeAppError(errors.toCommandError(signature), t);
    assert.equal(view.code, "UPD-013");
    assert.equal(view.summary, t("error.updateInstall.summary"));
    assert.equal(view.nextStep, t("error.updateInstall.next"));
    assert.equal(
      errors.describeErrorSummary(errors.toCommandError(signature), t),
      t("error.withDetail", { summary: t("error.updateInstall.summary"), detail: "signature verification failed" }),
    );
    assert.equal(errors.describeAppError(stale, t).summary, t("error.updateStale.summary"));
    const invalidUrl = { ...signature, code: "UPD-001", class: "user_fixable", message: "[UPD-001] Invalid update URL: empty host", detail: "Invalid update URL: empty host" };
    assert.equal(errors.describeAppError(invalidUrl, t).summary, t("error.update.summary"));
    assert.match(errors.describeErrorSummary(invalidUrl, t), /Invalid update URL: empty host/);
    for (const key of ["error.update.summary", "error.updateInstall.summary", "error.updateStale.summary"]) {
      assert.notEqual(t(key), key, `${key} has ${locale} copy`);
    }
  }
});

test("[FE-STATE-05] check rule 7 fails loudly when src/ is missing instead of passing with nothing scanned", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-no-src-"));
  try {
    // A tree with Rust code but no src/: the TypeScript scans (String(err), console, empty catch) see nothing.
    await mkdir(path.join(tmp, "crates", "demo", "src"), { recursive: true });
    await writeFile(path.join(tmp, "crates", "demo", "src", "lib.rs"), "pub fn ok() -> u8 { 1 }\n");
    const swallow = await checkErrorSwallowingAndPlaceholders(tmp);
    assert.deepEqual(swallow.findings.map((f) => `${f.rule} ${f.file}`), ["swallow-or-placeholder src"]);
    assert.match(swallow.findings[0].message, /src\/ is missing/);

    await mkdir(path.join(tmp, "src"));
    assert.deepEqual((await checkErrorSwallowingAndPlaceholders(tmp)).findings, [], "an existing src/ with no files is checked and clean");
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
