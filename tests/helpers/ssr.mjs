/**
 * 职责：向 tests/*.test.mjs 暴露统一的 SSR 模块加载、浏览器 IIFE 夹具打包与 Tailwind CSS 复用接口。
 * 边界与依赖：位于 tests/helpers 夹具层，底层编译委托 scripts/lib/test-bundler.mjs（esbuild），模块导入委托 scripts/lib/import-built.mjs。
 * 核心不变量：保持 bundleAndImport/bundleHarness/ssrLiveZustandPlugin 原有签名与语义不变，避免在测试目录直接读取源码触发静态门禁误报。
 */
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { importBuiltFile } from "../../scripts/lib/import-built.mjs";
import { buildBrowserIife, buildSsrBundle, loadTestTailwindCss } from "../../scripts/lib/test-bundler.mjs";

/**
 * Vite-compatible SSR plugin definition kept for backward compatibility.
 * Routes Zustand's `useSyncExternalStore` server snapshot to `api.getState()`.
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
  const outfile = await buildSsrBundle(outDir, entryPath, outFileName, { liveZustand });
  return importBuiltFile(outfile);
}

export async function bundleHarness(outDir, name, exportLines, opts = {}) {
  await mkdir(outDir, { recursive: true });
  const entryPath = path.join(outDir, `${name}.tsx`);
  await writeFile(entryPath, exportLines.join("\n"));
  return bundleAndImport(outDir, entryPath, `${name}.mjs`, opts);
}

export { buildBrowserIife as bundleBrowserIife, loadTestTailwindCss };
