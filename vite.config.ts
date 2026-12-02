import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { randomUUID } from "node:crypto";
import path from "path";

/**
 * Gives every `vite build` its own identity: compiled into the bundle as `__NOEXP_BUILD__` and
 * written to `dist/build-id.txt`, which the HTTP server reports on each event-stream connect.
 * A page left open from an earlier build sees the difference and asks to reload (STALE-PAGE-01).
 * The dev server has no build identity (`null`).
 */
function buildIdentity(): Plugin {
  let id: string | null = null;
  return {
    name: "noexp-build-identity",
    config(_config, { command }) {
      id = command === "build" ? `${new Date().toISOString()}-${randomUUID().slice(0, 8)}` : null;
      return { define: { __NOEXP_BUILD__: JSON.stringify(id) } };
    },
    generateBundle() {
      if (id !== null) this.emitFile({ type: "asset", fileName: "build-id.txt", source: `${id}\n` });
    },
  };
}

export default defineConfig({
  plugins: [react(), buildIdentity()],
  clearScreen: false,
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/crates/**", "**/target/**"],
    },
  },
  preview: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
  },
  build: {
    target: ["es2021", "chrome105", "safari15"],
    minify: "esbuild",
    sourcemap: false,
    rollupOptions: {
      output: {
        manualChunks: {
          "vendor-react": ["react", "react-dom"],
          "vendor-markdown": ["react-markdown", "remark-gfm"],
          "vendor-sandbox": ["sucrase"],
        },
      },
    },
  },
});
