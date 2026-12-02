import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import ts from "typescript";

const ROOT = path.resolve(import.meta.dirname, "..");

function toImport(...segments) {
  return path.join(ROOT, ...segments).split(path.sep).join("/");
}

test("GOV-021: transport wrappers take their argument types from the generated Command binding", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-transport-types-"));
  const harnessPath = path.join(tmpDir, "transport-command-types.ts");
  const transportImport = toImport("src", "core", "transport", "index.ts");
  const typesImport = toImport("src", "core", "transport", "types.ts");

  try {
    fs.writeFileSync(
      harnessPath,
      [
        `import type { ipc } from "${transportImport}";`,
        `import type { CommandArgs } from "${typesImport}";`,
        `type Ipc = typeof ipc;`,
        `type FirstParam<K extends keyof Ipc> = Ipc[K] extends (...args: infer P) => unknown ? P[0] : never;`,
        ``,
        `export const gitDiffArgs: CommandArgs<"get_git_diff"> = { conversationId: "c1" };`,
        `// @ts-expect-error a misspelled argument key is rejected by the binding`,
        `export const badGitDiffArgs: CommandArgs<"get_git_diff"> = { conversationID: "c1" };`,
        `// @ts-expect-error a command name that is not in the binding is rejected`,
        `export type UnknownCommand = CommandArgs<"no_such_command">;`,
        ``,
        `export const branch: FirstParam<"switchBranch"> = { conversationId: "c1", parentId: "p1", childId: "k1" };`,
        `// @ts-expect-error object-style wrappers reject keys the binding does not declare`,
        `export const badBranch: FirstParam<"switchBranch"> = { conversationId: "c1", parentId: "p1", childID: "k1" };`,
        ``,
        `export const ask: FirstParam<"resolveAsk"> = { requestId: "r1", approved: true };`,
        `// @ts-expect-error fields the wrapper does not default stay required`,
        `export const badAsk: FirstParam<"resolveAsk"> = { approved: true };`,
        ``,
        `export const runId: FirstParam<"cancelRun"> = "run-1";`,
        `// @ts-expect-error positional wrappers use the binding's field type`,
        `export const badRunId: FirstParam<"cancelRun"> = 1;`,
        ``,
        `export const queued: FirstParam<"enqueueMessage"> = { conversationId: "c1", content: "hi" };`,
        `// @ts-expect-error the binding's Attachment type is enforced on defaulted fields`,
        `export const badQueued: FirstParam<"enqueueMessage"> = { conversationId: "c1", content: "hi", attachments: ["x"] };`,
      ].join("\n"),
    );

    const program = ts.createProgram([harnessPath], {
      strict: true,
      noEmit: true,
      skipLibCheck: true,
      allowImportingTsExtensions: true,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      lib: ["lib.es2022.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"],
      baseUrl: ROOT,
      paths: { "@/*": ["src/*"] },
    });
    const diagnostics = ts
      .getPreEmitDiagnostics(program, program.getSourceFile(harnessPath))
      .map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n"));
    assert.deepEqual(
      diagnostics,
      [],
      `Transport command typing check failed:\n${diagnostics.join("\n")}`,
    );
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test("GOV-031: desktop invoke and HTTP receive the one binding-typed argument object", () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "noexp-transport-args-"));
  const harnessPath = path.join(tmpDir, "transport-command-args.ts");
  const typesImport = toImport("src", "core", "transport", "types.ts");
  const queueImport = toImport("src", "core", "transport", "queueCommands.ts");

  try {
    fs.writeFileSync(
      harnessPath,
      [
        `import type { CommandInvoker } from "${typesImport}";`,
        `import { createQueueTransport } from "${queueImport}";`,
        ``,
        `declare const callCommand: CommandInvoker;`,
        `export const queue = createQueueTransport(callCommand);`,
        `export const ok = callCommand({ cmd: "list_queued_messages", args: { conversationId: "c1" } });`,
        `// @ts-expect-error the invoker has no second, desktop-only argument encoding`,
        `export const twoEncodings = callCommand({ cmd: "list_queued_messages", args: { conversationId: "c1" } }, { conversation_id: "c1" });`,
      ].join("\n"),
    );

    const program = ts.createProgram([harnessPath], {
      strict: true,
      noEmit: true,
      skipLibCheck: true,
      allowImportingTsExtensions: true,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      lib: ["lib.es2022.d.ts", "lib.dom.d.ts", "lib.dom.iterable.d.ts"],
      baseUrl: ROOT,
      paths: { "@/*": ["src/*"] },
    });
    const diagnostics = ts
      .getPreEmitDiagnostics(program)
      .filter((d) => d.file && !d.file.fileName.includes("node_modules"))
      .map((d) => `${d.file.fileName}: ${ts.flattenDiagnosticMessageText(d.messageText, "\n")}`);
    assert.deepEqual(diagnostics, [], `Transport argument encoding check failed:\n${diagnostics.join("\n")}`);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
