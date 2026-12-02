import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { importBuiltFile } from "../../scripts/lib/import-built.mjs";

/**
 * Vite SSR plugin that routes Zustand's `useSyncExternalStore` server snapshot
 * to `api.getState()` so `renderToStaticMarkup` renders live store state in Node tests.
 */
export const ssrLiveZustandPlugin = {
  name: "ssr-live-zustand",
  enforce: "pre",
  resolveId(id) {
    if (id === "zustand") return "\0ssr-live-zustand";
    return null;
  },
  load(id) {
    if (id !== "\0ssr-live-zustand") return null;
    return [
      `import React from "react";`,
      `import { createStore } from "zustand/vanilla";`,
      `const identity = (arg) => arg;`,
      `export function useStore(api, selector = identity) {`,
      `  const get = () => selector(api.getState());`,
      `  return React.useSyncExternalStore(api.subscribe, get, get);`,
      `}`,
      `const createImpl = (createState) => {`,
      `  const api = createStore(createState);`,
      `  const useBoundStore = (selector) => useStore(api, selector);`,
      `  Object.assign(useBoundStore, api);`,
      `  return useBoundStore;`,
      `};`,
      `export const create = (createState) => (createState ? createImpl(createState) : createImpl);`,
    ].join("\n");
  },
};

export async function bundleAndImport(
  outDir,
  entryPath,
  outFileName,
  { liveZustand = false } = {},
) {
  await build({
    configFile: false,
    logLevel: "silent",
    plugins: liveZustand ? [ssrLiveZustandPlugin] : [],
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return importBuiltFile(path.join(outDir, outFileName));
}

export async function bundleHarness(outDir, name, exportLines, opts = {}) {
  await mkdir(outDir, { recursive: true });
  const entryPath = path.join(outDir, `${name}.tsx`);
  await writeFile(entryPath, exportLines.join("\n"));
  return bundleAndImport(outDir, entryPath, `${name}.mjs`, opts);
}
