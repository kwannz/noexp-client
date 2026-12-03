// The one place tests and the bench get a scratch folder for bundles and fixtures (DBG-01).
//
// Folders live under the OS temp directory, never in the repository, so a run that is killed
// before its cleanup leaves nothing in the working tree and two runs never share a folder.
// Vite's SSR bundles keep `react` and other packages as bare imports, so each scratch root
// links the repository's node_modules beside the folder handed out; Node walks up to it and
// resolves the same real package files the tests import, so there is one React instance.
// The folder handed out is a child of that root, which keeps the link safe from Vite's
// `emptyOutDir`. Every root is removed when the process exits, after the caller's own cleanup.
import { mkdirSync, mkdtempSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const roots = new Set();

process.once("exit", () => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

/** Creates a fresh, empty folder named after `name` under the OS temp directory. */
export function scratchDir(name) {
  const root = mkdtempSync(path.join(tmpdir(), `noexp-${name}-`));
  roots.add(root);
  // "junction" lets Windows link a folder without extra rights; other systems ignore it.
  symlinkSync(path.join(REPO, "node_modules"), path.join(root, "node_modules"), "junction");
  const dir = path.join(root, "work");
  mkdirSync(dir);
  return dir;
}
