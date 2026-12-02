import { parseAppError } from "@/core/errors";
import { transform } from "sucrase";
import type { ArtifactPreview } from "@/core/artifacts";
import type { ResolvedTheme } from "@/core/theme";

const PREVIEWABLE_LANGS = new Set([
  "slides",
  "html",
  "htm",
  "svg",
  "jsx",
  "tsx",
  "react",
]);

export function isPreviewableLanguage(lang: string): boolean {
  const clean = lang.trim().toLowerCase().split(/\s+/)[0] ?? "";
  return PREVIEWABLE_LANGS.has(clean);
}

/**
 * Derives a clean human-readable title from HTML/SVG/React artifact source.
 */
export function extractArtifactTitle(language: string, code: string): string {
  const lang = (language.trim().toLowerCase().split(/\s+/)[0] ?? "").toLowerCase();
  // CREAO-05: a slide outline's first line is the deck title.
  if (lang === "slides") return (code.trim().split("\n")[0] ?? "").replace(/^#{1,6}\s+/, "").trim().slice(0, 100);
  if (lang === "html" || lang === "htm") {
    const titleMatch = /<title[^>]*>([^<]{1,80})<\/title>/i.exec(code);
    if (titleMatch?.[1]?.trim()) return titleMatch[1].trim();
    const h1Match = /<h1[^>]*>([^<]{1,64})<\/h1>/i.exec(code);
    if (h1Match?.[1]?.trim()) return h1Match[1].trim();
    if (/three|webgl|canvas/i.test(code)) return "Interactive 3D / Canvas Scene";
    return "HTML Live App";
  }
  if (lang === "svg") {
    const titleMatch = /<title[^>]*>([^<]{1,64})<\/title>/i.exec(code);
    if (titleMatch?.[1]?.trim()) return titleMatch[1].trim();
    return "SVG Graphic";
  }
  const compMatch =
    /\bexport\s+default\s+function\s+([A-Za-z_$][\w$]*)/.exec(code) ??
    /\bfunction\s+([A-Z][\w$]*)\s*\(/.exec(code) ??
    /\bconst\s+([A-Z][\w$]*)\s*=/.exec(code);
  if (compMatch?.[1]) return `${compMatch[1]} (${lang.toUpperCase()})`;
  return `${lang.toUpperCase()} Component`;
}

/**
 * Extracts all previewable fenced code blocks from a markdown message.
 */
export function extractPreviewableArtifacts(
  content: string,
  messageId: string,
): ArtifactPreview[] {
  if (!content) return [];
  const fenceRe = /```([^\n`]*)\n([\s\S]*?)```/g;
  let match: RegExpExecArray | null;
  const results: ArtifactPreview[] = [];
  let idx = 0;
  while ((match = fenceRe.exec(content)) !== null) {
    const info = (match[1] ?? "").trim();
    const lang = (info.split(/\s+/)[0] ?? "").toLowerCase();
    const code = (match[2] ?? "").replace(/\n$/, "");
    if (lang && code.trim() && isPreviewableLanguage(lang)) {
      results.push({
        id: `${messageId}-${idx}-${lang}-${code.length}`,
        title: extractArtifactTitle(lang, code),
        language: lang,
        code,
        messageId,
      });
      idx++;
    }
  }
  return results;
}

/**
 * Scans markdown content and returns the latest previewable fenced code block (if any).
 */
export function extractLatestPreviewableArtifact(
  content: string,
  messageId: string,
): ArtifactPreview | null {
  const all = extractPreviewableArtifacts(content, messageId);
  return all.length > 0 ? all[all.length - 1] : null;
}

/**
 * Strips static ES module imports of React (provided in sandbox scope)
 * and normalizes `export default` into a bindable `const __DefaultExport__ = ...`.
 */
function preprocessReactModule(source: string): string {
  let code = source.replace(
    /^\s*import\s+(?:type\s+)?[\s\S]*?from\s+["'](?:react|react-dom(?:\/client)?)["'];?\s*$/gm,
    "",
  );
  code = code.replace(/^\s*import\s+type\s+[\s\S]*?;?\s*$/gm, "");

  let exportedName: string | null = null;
  code = code.replace(
    /\bexport\s+default\s+function\s+([A-Za-z_$][\w$]*)\s*\(/,
    (_m, name: string) => {
      exportedName = name;
      return `function ${name}(`;
    },
  );

  code = code.replace(/\bexport\s+default\s+function\s*\(/, () => {
    exportedName = "__DefaultExport__";
    return "function __DefaultExport__(";
  });

  if (!exportedName) {
    code = code.replace(/\bexport\s+default\s+/, () => {
      exportedName = "__DefaultExport__";
      return "const __DefaultExport__ = ";
    });
  }

  code = code.replace(/\bexport\s+(?=(?:const|let|var|function|class)\b)/g, "");

  if (exportedName && exportedName !== "__DefaultExport__") {
    code += `\nconst __DefaultExport__ = ${exportedName};`;
  }
  return code;
}

/**
 * Lightweight bridge injected into every Live Studio iframe.
 * - Handles live theme switching via postMessage without reloading the iframe or killing WebGL.
 * - Handles resize synchronization so Three.js / WebGL / Canvas never gets stuck at 0x0.
 * - Captures runtime errors, unhandled rejections, console.error/warn, and WebGL context loss.
 */
const PRISM_SANDBOX_BRIDGE_SCRIPT = `<script data-prism-bridge="1">
(function () {
  if (window.__prismBridgeInstalled) return;
  window.__prismBridgeInstalled = true;

  function post(type, payload) {
    try {
      window.parent.postMessage(Object.assign({ __prismSandbox: true, type: type }, payload || {}), "*");
    } catch (err) {
      if (typeof console !== "undefined" && console.warn) console.warn(err);
    }
  }

  function formatArg(arg) {
    if (arg instanceof Error) return arg.stack || arg.message || String(arg);
    if (typeof arg === "string") return arg;
    try { return JSON.stringify(arg); } catch (_) { return String(arg); }
  }

  var origError = console.error;
  console.error = function () {
    var args = Array.prototype.slice.call(arguments);
    post("console", { level: "error", message: args.map(formatArg).join(" ") });
    if (origError) origError.apply(console, args);
  };

  var origWarn = console.warn;
  console.warn = function () {
    var args = Array.prototype.slice.call(arguments);
    post("console", { level: "warn", message: args.map(formatArg).join(" ") });
    if (origWarn) origWarn.apply(console, args);
  };

  window.addEventListener("error", function (ev) {
    var el = ev && ev.target;
    if (el && el !== window && (el.tagName === "SCRIPT" || el.tagName === "LINK")) {
      post("console", { level: "error", message: "Resource failed to load: " + (el.src || el.href || el.tagName.toLowerCase()) });
      return;
    }
    var msg = ev && ev.error && ev.error.stack ? ev.error.stack : (ev && ev.message ? ev.message : "Runtime error");
    post("console", { level: "error", message: String(msg) });
  }, true);

  document.addEventListener("securitypolicyviolation", function (ev) {
    post("console", { level: "error", message: "Blocked by the preview security policy (" + ev.effectiveDirective + "): " + (ev.blockedURI || "inline") });
  });

  window.addEventListener("unhandledrejection", function (ev) {
    var reason = ev && ev.reason;
    var msg = reason && reason.stack ? reason.stack : String(reason || "Unhandled promise rejection");
    post("console", { level: "error", message: msg });
  });

  document.addEventListener("webglcontextlost", function (ev) {
    post("console", { level: "warn", message: "WebGL context lost — attempting automatic recovery." });
    if (ev && typeof ev.preventDefault === "function") ev.preventDefault();
  }, true);

  function applyTheme(theme) {
    var dark = theme === "dark";
    var root = document.documentElement;
    root.dataset.prismTheme = dark ? "dark" : "light";
    root.style.setProperty("--prism-bg", dark ? "#0C0D10" : "#F8F6F3");
    root.style.setProperty("--prism-fg", dark ? "#F5F6F8" : "#16181A");
    root.style.setProperty("--prism-err-bg", dark ? "#1D2027" : "#FEF4F4");
    root.style.setProperty("--prism-err-fg", dark ? "#F4787C" : "#D6363E");
  }

  window.addEventListener("message", function (ev) {
    var data = ev && ev.data;
    if (!data || typeof data !== "object") return;
    if (data.type === "prism:theme" && (data.theme === "dark" || data.theme === "light")) {
      applyTheme(data.theme);
    } else if (data.type === "prism:resize") {
      requestAnimationFrame(function () {
        window.dispatchEvent(new Event("resize"));
      });
    }
  });

  // Ensure canvases / Three.js scenes receive a clean resize once layout settles
  window.addEventListener("load", function () {
    requestAnimationFrame(function () {
      window.dispatchEvent(new Event("resize"));
      post("ready", { width: window.innerWidth, height: window.innerHeight });
    });
  });
})();
</script>`;

function injectBridgeIntoFullHtml(html: string): string {
  const headOpen = /<head(\s[^>]*)?>/i;
  if (headOpen.test(html)) {
    return html.replace(headOpen, (m) => `${m}\n${PRISM_SANDBOX_BRIDGE_SCRIPT}`);
  }
  const htmlOpen = /<html(\s[^>]*)?>/i;
  if (htmlOpen.test(html)) {
    return html.replace(
      htmlOpen,
      (m) => `${m}\n<head>${PRISM_SANDBOX_BRIDGE_SCRIPT}</head>`,
    );
  }
  return `${PRISM_SANDBOX_BRIDGE_SCRIPT}\n${html}`;
}

const OFFLINE_REACT_RUNTIME = `
(function() {
  const SVG_NS = "http://www.w3.org/2000/svg";
  const SVG_TAGS = new Set(["svg","path","circle","rect","line","polyline","polygon","g","defs","linearGradient","stop","text","tspan","ellipse"]);
  const Fragment = Symbol("Fragment");

  function createElement(type, props, ...children) {
    const flat = [];
    const push = (c) => {
      if (Array.isArray(c)) c.forEach(push);
      else if (c !== null && c !== undefined && c !== false && c !== true) flat.push(c);
    };
    children.forEach(push);
    return { type, props: Object.assign({}, props || {}, { children: flat }) };
  }

  const hookStates = new Map();
  let currentCompKey = "";
  let hookIdx = 0;
  let rootComp = null;
  let rootEl = null;
  let pendingEffects = [];

  function rerender() {
    if (!rootComp || !rootEl) return;
    pendingEffects = [];
    const dom = renderVNode(createElement(rootComp, null), "0", false);
    rootEl.innerHTML = "";
    if (dom) rootEl.appendChild(dom);
    const effects = pendingEffects.slice();
    pendingEffects = [];
    effects.forEach((fn) => { try { fn(); } catch (e) { showError(e); } });
  }

  function getSlots() {
    let slots = hookStates.get(currentCompKey);
    if (!slots) { slots = []; hookStates.set(currentCompKey, slots); }
    return slots;
  }

  function useState(init) {
    const slots = getSlots();
    const idx = hookIdx++;
    const key = currentCompKey;
    if (!(idx in slots)) {
      slots[idx] = typeof init === "function" ? init() : init;
    }
    const setState = (next) => {
      const s = hookStates.get(key);
      if (!s) return;
      const val = typeof next === "function" ? next(s[idx]) : next;
      if (!Object.is(val, s[idx])) {
        s[idx] = val;
        rerender();
      }
    };
    return [slots[idx], setState];
  }

  function useRef(init) {
    const slots = getSlots();
    const idx = hookIdx++;
    if (!(idx in slots)) slots[idx] = { current: init };
    return slots[idx];
  }

  function useMemo(factory, deps) {
    const slots = getSlots();
    const idx = hookIdx++;
    const prev = slots[idx];
    const changed = !prev || !deps || !prev.deps || deps.length !== prev.deps.length || deps.some((d, i) => !Object.is(d, prev.deps[i]));
    if (changed) {
      slots[idx] = { value: factory(), deps };
    }
    return slots[idx].value;
  }

  function useCallback(fn, deps) {
    return useMemo(() => fn, deps);
  }

  function useEffect(effect, deps) {
    const slots = getSlots();
    const idx = hookIdx++;
    const prev = slots[idx];
    const changed = !prev || !deps || !prev.deps || deps.length !== prev.deps.length || deps.some((d, i) => !Object.is(d, prev.deps[i]));
    if (changed) {
      slots[idx] = { deps, cleanup: prev ? prev.cleanup : null };
      pendingEffects.push(() => {
        if (slots[idx].cleanup) {
          try {
            slots[idx].cleanup();
          } catch (err) {
            if (typeof console !== "undefined" && console.warn) console.warn(err);
          }
        }
        const res = effect();
        slots[idx].cleanup = typeof res === "function" ? res : null;
      });
    }
  }

  function renderVNode(vnode, path, inSvg) {
    if (vnode === null || vnode === undefined || typeof vnode === "boolean") {
      return document.createTextNode("");
    }
    if (typeof vnode === "string" || typeof vnode === "number") {
      return document.createTextNode(String(vnode));
    }
    if (Array.isArray(vnode)) {
      const frag = document.createDocumentFragment();
      vnode.forEach((c, i) => frag.appendChild(renderVNode(c, path + "." + i, inSvg)));
      return frag;
    }
    if (vnode.type === Fragment) {
      const frag = document.createDocumentFragment();
      (vnode.props.children || []).forEach((c, i) => frag.appendChild(renderVNode(c, path + "." + i, inSvg)));
      return frag;
    }
    if (typeof vnode.type === "function") {
      const prevKey = currentCompKey;
      const prevIdx = hookIdx;
      currentCompKey = path + ":" + (vnode.type.name || "C");
      hookIdx = 0;
      const rendered = vnode.type(vnode.props || {});
      currentCompKey = prevKey;
      hookIdx = prevIdx;
      return renderVNode(rendered, path + ".0", inSvg);
    }

    const isSvg = inSvg || SVG_TAGS.has(vnode.type);
    const el = isSvg ? document.createElementNS(SVG_NS, vnode.type) : document.createElement(vnode.type);
    const props = vnode.props || {};
    for (const [k, v] of Object.entries(props)) {
      if (k === "children" || k === "key" || v === undefined || v === null) continue;
      if (k === "className") {
        if (isSvg) el.setAttribute("class", String(v));
        else el.className = String(v);
      } else if (k === "style" && typeof v === "object") {
        for (const [sk, sv] of Object.entries(v)) {
          if (sv === undefined || sv === null) continue;
          const numPx = typeof sv === "number" && !/^(opacity|zIndex|fontWeight|lineHeight|flex|flexGrow|flexShrink|order|gridColumn|gridRow)$/.test(sk);
          el.style[sk] = numPx ? sv + "px" : String(sv);
        }
      } else if (k === "dangerouslySetInnerHTML" && v && typeof v.__html === "string") {
        el.innerHTML = v.__html;
      } else if (k.startsWith("on") && typeof v === "function") {
        const evName = k.slice(2).toLowerCase();
        el.addEventListener(evName === "doubleclick" ? "dblclick" : evName, v);
      } else if (k === "value" || k === "checked" || k === "disabled" || k === "selected") {
        el[k] = v;
        if (typeof v === "boolean") {
          if (v) el.setAttribute(k, "");
        } else {
          el.setAttribute(k, String(v));
        }
      } else if (typeof v === "boolean") {
        if (v) el.setAttribute(k, "");
      } else {
        el.setAttribute(k, String(v));
      }
    }
    (props.children || []).forEach((c, i) => {
      el.appendChild(renderVNode(c, path + "." + i, isSvg));
    });
    return el;
  }

  function showError(err) {
    console.error(err);
    const app = document.getElementById("app");
    if (!app) return;
    const pre = document.createElement("div");
    pre.className = "err";
    pre.textContent = String(err && err.stack ? err.stack : err);
    app.innerHTML = "";
    app.appendChild(pre);
  }

  window.React = { createElement, Fragment, useState, useEffect, useMemo, useRef, useCallback };
  window.__mountOffline = function(Comp) {
    rootComp = Comp;
    rootEl = document.getElementById("app");
    rerender();
  };
  window.__showSandboxError = showError;
})();
`;

/**
 * Builds a self-contained HTML document for the Live Studio iframe.
 * Uses CSS variables (--prism-bg / --prism-fg) updated live via postMessage so
 * host theme switches NEVER remount or destroy live WebGL/Three.js scenes.
 */
export function buildArtifactSrcDoc(
  language: string,
  code: string,
  initialTheme: ResolvedTheme = "dark",
): string {
  const lang = (language.trim().toLowerCase().split(/\s+/)[0] ?? "").toLowerCase();
  const bg = initialTheme === "dark" ? "#0C0D10" : "#F8F6F3";
  const fg = initialTheme === "dark" ? "#F5F6F8" : "#16181A";
  const errBg = initialTheme === "dark" ? "#1D2027" : "#FEF4F4";
  const errFg = initialTheme === "dark" ? "#F4787C" : "#D6363E";

  if (lang === "html" || lang === "htm") {
    if (/<html[\s>]/i.test(code)) {
      return injectBridgeIntoFullHtml(code);
    }
    return `<!doctype html>
<html data-prism-theme="${initialTheme}" style="--prism-bg:${bg};--prism-fg:${fg};--prism-err-bg:${errBg};--prism-err-fg:${errFg};">
<head>
  <meta charset="utf-8" />
  ${PRISM_SANDBOX_BRIDGE_SCRIPT}
  <style>
    html, body { margin: 0; min-height: 100%; background: var(--prism-bg); color: var(--prism-fg); font-family: Instrument Sans, Inter, -apple-system, sans-serif; }
    body { padding: 20px; box-sizing: border-box; }
  </style>
</head>
<body>${code}</body>
</html>`;
  }

  if (lang === "svg") {
    return `<!doctype html>
<html data-prism-theme="${initialTheme}" style="--prism-bg:${bg};--prism-fg:${fg};--prism-err-bg:${errBg};--prism-err-fg:${errFg};">
<head>
  <meta charset="utf-8" />
  ${PRISM_SANDBOX_BRIDGE_SCRIPT}
  <style>
    html, body { margin: 0; height: 100%; background: var(--prism-bg); display: flex; align-items: center; justify-content: center; padding: 16px; box-sizing: border-box; }
    svg { max-width: 100%; max-height: 100%; }
  </style>
</head>
<body>${code}</body>
</html>`;
  }

  // Offline JSX / TSX / React compilation via Sucrase
  let compiledJs = "";
  let compileError: string | null = null;
  try {
    const normalized = preprocessReactModule(code);
    const result = transform(normalized, {
      transforms: ["typescript", "jsx"],
      jsxPragma: "React.createElement",
      jsxFragmentPragma: "React.Fragment",
      production: true,
    });
    compiledJs = result.code.replace(/<\/script>/gi, "<\\/script>");
  } catch (err) {
    compileError = parseAppError(err).message;
  }

  if (compileError) {
    const escaped = compileError
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
    const serializedErr = JSON.stringify(`JSX Compile Error:\n${compileError}`).replace(
      /<\/script>/gi,
      "<\\/script>",
    );
    return `<!doctype html>
<html data-prism-theme="${initialTheme}" style="--prism-bg:${bg};--prism-fg:${fg};--prism-err-bg:${errBg};--prism-err-fg:${errFg};">
<head>
  <meta charset="utf-8" />
  ${PRISM_SANDBOX_BRIDGE_SCRIPT}
  <style>
    body { margin: 0; padding: 20px; background: var(--prism-bg); color: var(--prism-fg); font-family: JetBrains Mono, monospace; }
    .err { color: var(--prism-err-fg); background: var(--prism-err-bg); border: 1px solid rgba(214,54,62,0.35); padding: 14px; border-radius: 10px; font-size: 12px; white-space: pre-wrap; }
  </style>
</head>
<body>
  <div class="err">JSX Compile Error:\n${escaped}</div>
  <script>console.error(${serializedErr});</script>
</body>
</html>`;
  }

  return `<!doctype html>
<html data-prism-theme="${initialTheme}" style="--prism-bg:${bg};--prism-fg:${fg};--prism-err-bg:${errBg};--prism-err-fg:${errFg};">
<head>
  <meta charset="utf-8" />
  ${PRISM_SANDBOX_BRIDGE_SCRIPT}
  <style>
    * { box-sizing: border-box; }
    body { margin: 0; padding: 20px; background: var(--prism-bg); color: var(--prism-fg); font-family: Instrument Sans, Inter, -apple-system, sans-serif; }
    .err { color: var(--prism-err-fg); background: var(--prism-err-bg); border: 1px solid rgba(214,54,62,0.35); padding: 12px; border-radius: 8px; font-family: JetBrains Mono, monospace; font-size: 12px; white-space: pre-wrap; }
  </style>
</head>
<body>
  <div id="app"></div>
  <script>${OFFLINE_REACT_RUNTIME}</script>
  <script>
    window.addEventListener("error", function(e) {
      window.__showSandboxError(e.error || e.message);
    });
    try {
      const { useState, useEffect, useMemo, useRef, useCallback, Fragment } = React;
      ${compiledJs}
      const Comp =
        typeof __DefaultExport__ !== "undefined" ? __DefaultExport__ :
        typeof App !== "undefined" ? App :
        typeof Component !== "undefined" ? Component : null;
      if (typeof Comp === "function") {
        window.__mountOffline(Comp);
      } else {
        window.__showSandboxError("Export a default React component (or declare App / Component) to render live preview.");
      }
    } catch (err) {
      window.__showSandboxError(err);
    }
  </script>
</body>
</html>`;
}
