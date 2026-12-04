/**
 * 职责：从 Markdown 代码围栏提取可预览产物（HTML/SVG/React/Slides）并生成带实时主题桥接与离线 React 运行时的沙箱 `srcDoc`。
 * 边界与依赖：归属 `src/core/`，依赖 `sucrase` 与 `@/core/errors`，零业务层反向依赖。
 * 核心不变量/约束：宿主主题切换通过 `postMessage` 更新 CSS 变量而不重载 iframe/WebGL；所有异常与 CSP 拒绝统一回传父窗口。
 */
import { transform } from "sucrase";
import type { ArtifactPreview } from "@/core/artifacts";
import { parseAppError } from "@/core/errors";
import type { ResolvedTheme } from "@/core/theme";

const PREVIEWABLE_LANGS = new Set(["slides", "html", "htm", "svg", "jsx", "tsx", "react"]);
const normLang = (language: string): string => (language.trim().toLowerCase().split(/\s+/)[0] ?? "").toLowerCase();

export function isPreviewableLanguage(lang: string): boolean {
  return PREVIEWABLE_LANGS.has(normLang(lang));
}

export function extractArtifactTitle(language: string, code: string): string {
  const lang = normLang(language);
  if (lang === "slides") return (code.trim().split("\n")[0] ?? "").replace(/^#{1,6}\s+/, "").trim().slice(0, 100);
  if (lang === "html" || lang === "htm") {
    const titleMatch = /<title[^>]*>([^<]{1,80})<\/title>/i.exec(code) ?? /<h1[^>]*>([^<]{1,64})<\/h1>/i.exec(code);
    if (titleMatch?.[1]?.trim()) return titleMatch[1].trim();
    return /three|webgl|canvas/i.test(code) ? "Interactive 3D / Canvas Scene" : "HTML Live App";
  }
  if (lang === "svg") return /<title[^>]*>([^<]{1,64})<\/title>/i.exec(code)?.[1]?.trim() || "SVG Graphic";
  const compMatch =
    /\bexport\s+default\s+function\s+([A-Za-z_$][\w$]*)/.exec(code) ??
    /\bfunction\s+([A-Z][\w$]*)\s*\(/.exec(code) ??
    /\bconst\s+([A-Z][\w$]*)\s*=/.exec(code);
  return compMatch?.[1] ? `${compMatch[1]} (${lang.toUpperCase()})` : `${lang.toUpperCase()} Component`;
}

export function extractPreviewableArtifacts(content: string, messageId: string): ArtifactPreview[] {
  if (!content) return [];
  const fenceRe = /```([^\n`]*)\n([\s\S]*?)```/g;
  const results: ArtifactPreview[] = [];
  let match: RegExpExecArray | null;
  let idx = 0;
  while ((match = fenceRe.exec(content)) !== null) {
    const lang = normLang(match[1] ?? "");
    const code = (match[2] ?? "").replace(/\n$/, "");
    if (lang && code.trim() && isPreviewableLanguage(lang)) {
      results.push({ id: `${messageId}-${idx++}-${lang}-${code.length}`, title: extractArtifactTitle(lang, code), language: lang, code, messageId });
    }
  }
  return results;
}

export function extractLatestPreviewableArtifact(content: string, messageId: string): ArtifactPreview | null {
  const all = extractPreviewableArtifacts(content, messageId);
  return all.length > 0 ? all[all.length - 1] : null;
}

function preprocessReactModule(source: string): string {
  let code = source
    .replace(/^\s*import\s+(?:type\s+)?[\s\S]*?from\s+["'](?:react|react-dom(?:\/client)?)["'];?\s*$/gm, "")
    .replace(/^\s*import\s+type\s+[\s\S]*?;?\s*$/gm, "");
  let exportedName: string | null = null;
  code = code.replace(/\bexport\s+default\s+function\s+([A-Za-z_$][\w$]*)\s*\(/, (_m, name: string) => {
    exportedName = name;
    return `function ${name}(`;
  });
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
  if (exportedName && exportedName !== "__DefaultExport__") code += `\nconst __DefaultExport__ = ${exportedName};`;
  return code;
}

const PRISM_SANDBOX_BRIDGE_SCRIPT = `<script data-prism-bridge="1">
(function () {
  if (window.__prismBridgeInstalled) return;
  window.__prismBridgeInstalled = true;
  function post(type, payload) {
    try { window.parent.postMessage(Object.assign({ __prismSandbox: true, type: type }, payload || {}), "*"); }
    catch (err) { if (typeof console !== "undefined" && console.warn) console.warn(err); }
  }
  function formatArg(arg) {
    if (arg instanceof Error) return arg.stack || arg.message || String(arg);
    if (typeof arg === "string") return arg;
    try { return JSON.stringify(arg); } catch (_) { return String(arg); }
  }
  function wrapConsole(level, orig) {
    return function () {
      var args = Array.prototype.slice.call(arguments);
      post("console", { level: level, message: args.map(formatArg).join(" ") });
      if (orig) orig.apply(console, args);
    };
  }
  console.error = wrapConsole("error", console.error);
  console.warn = wrapConsole("warn", console.warn);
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
    var r = ev && ev.reason;
    post("console", { level: "error", message: r && r.stack ? r.stack : String(r || "Unhandled promise rejection") });
  });
  document.addEventListener("webglcontextlost", function (ev) {
    post("console", { level: "warn", message: "WebGL context lost — attempting automatic recovery." });
    if (ev && typeof ev.preventDefault === "function") ev.preventDefault();
  }, true);
  function applyTheme(theme) {
    var dark = theme === "dark", root = document.documentElement;
    root.dataset.prismTheme = dark ? "dark" : "light";
    root.style.setProperty("--prism-bg", dark ? "#0C0D10" : "#F8F6F3");
    root.style.setProperty("--prism-fg", dark ? "#F5F6F8" : "#16181A");
    root.style.setProperty("--prism-err-bg", dark ? "#1D2027" : "#FEF4F4");
    root.style.setProperty("--prism-err-fg", dark ? "#F4787C" : "#D6363E");
  }
  window.addEventListener("message", function (ev) {
    var data = ev && ev.data;
    if (!data || typeof data !== "object") return;
    if (data.type === "prism:theme" && (data.theme === "dark" || data.theme === "light")) applyTheme(data.theme);
    else if (data.type === "prism:resize") requestAnimationFrame(function () { window.dispatchEvent(new Event("resize")); });
  });
  window.addEventListener("load", function () {
    requestAnimationFrame(function () {
      window.dispatchEvent(new Event("resize"));
      post("ready", { width: window.innerWidth, height: window.innerHeight });
    });
  });
})();
</script>`;

function injectBridgeIntoFullHtml(html: string): string {
  if (/<head(\s[^>]*)?>/i.test(html)) return html.replace(/<head(\s[^>]*)?>/i, (m) => `${m}\n${PRISM_SANDBOX_BRIDGE_SCRIPT}`);
  if (/<html(\s[^>]*)?>/i.test(html)) return html.replace(/<html(\s[^>]*)?>/i, (m) => `${m}\n<head>${PRISM_SANDBOX_BRIDGE_SCRIPT}</head>`);
  return `${PRISM_SANDBOX_BRIDGE_SCRIPT}\n${html}`;
}

const OFFLINE_REACT_RUNTIME = `(function() {
  const SVG_NS = "http://www.w3.org/2000/svg";
  const SVG_TAGS = new Set(["svg","path","circle","rect","line","polyline","polygon","g","defs","linearGradient","stop","text","tspan","ellipse"]);
  const Fragment = Symbol("Fragment");
  function createElement(type, props, ...children) {
    const flat = [], push = (c) => {
      if (Array.isArray(c)) c.forEach(push);
      else if (c !== null && c !== undefined && c !== false && c !== true) flat.push(c);
    };
    children.forEach(push);
    return { type, props: Object.assign({}, props || {}, { children: flat }) };
  }
  const hookStates = new Map();
  let currentCompKey = "", hookIdx = 0, rootComp = null, rootEl = null, pendingEffects = [];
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
    let s = hookStates.get(currentCompKey);
    if (!s) { s = []; hookStates.set(currentCompKey, s); }
    return s;
  }
  const depsChanged = (prev, deps) => !prev || !deps || !prev.deps || deps.length !== prev.deps.length || deps.some((d, i) => !Object.is(d, prev.deps[i]));
  function useState(init) {
    const slots = getSlots(), idx = hookIdx++, key = currentCompKey;
    if (!(idx in slots)) slots[idx] = typeof init === "function" ? init() : init;
    return [slots[idx], (next) => {
      const s = hookStates.get(key);
      if (!s) return;
      const val = typeof next === "function" ? next(s[idx]) : next;
      if (!Object.is(val, s[idx])) { s[idx] = val; rerender(); }
    }];
  }
  function useRef(init) {
    const slots = getSlots(), idx = hookIdx++;
    if (!(idx in slots)) slots[idx] = { current: init };
    return slots[idx];
  }
  function useMemo(factory, deps) {
    const slots = getSlots(), idx = hookIdx++;
    if (depsChanged(slots[idx], deps)) slots[idx] = { value: factory(), deps };
    return slots[idx].value;
  }
  const useCallback = (fn, deps) => useMemo(() => fn, deps);
  function useEffect(effect, deps) {
    const slots = getSlots(), idx = hookIdx++, prev = slots[idx];
    if (depsChanged(prev, deps)) {
      slots[idx] = { deps, cleanup: prev ? prev.cleanup : null };
      pendingEffects.push(() => {
        if (slots[idx].cleanup) {
          try { slots[idx].cleanup(); } catch (err) { if (typeof console !== "undefined" && console.warn) console.warn(err); }
        }
        const res = effect();
        slots[idx].cleanup = typeof res === "function" ? res : null;
      });
    }
  }
  function renderVNode(vnode, path, inSvg) {
    if (vnode === null || vnode === undefined || typeof vnode === "boolean") return document.createTextNode("");
    if (typeof vnode === "string" || typeof vnode === "number") return document.createTextNode(String(vnode));
    if (Array.isArray(vnode) || vnode.type === Fragment) {
      const frag = document.createDocumentFragment();
      const list = Array.isArray(vnode) ? vnode : (vnode.props.children || []);
      list.forEach((c, i) => frag.appendChild(renderVNode(c, path + "." + i, inSvg)));
      return frag;
    }
    if (typeof vnode.type === "function") {
      const prevKey = currentCompKey, prevIdx = hookIdx;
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
        if (isSvg) el.setAttribute("class", String(v)); else el.className = String(v);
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
        if (typeof v !== "boolean") el.setAttribute(k, String(v)); else if (v) el.setAttribute(k, "");
      } else if (typeof v === "boolean") {
        if (v) el.setAttribute(k, "");
      } else {
        el.setAttribute(k, String(v));
      }
    }
    (props.children || []).forEach((c, i) => el.appendChild(renderVNode(c, path + "." + i, isSvg)));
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
  window.__mountOffline = function(Comp) { rootComp = Comp; rootEl = document.getElementById("app"); rerender(); };
  window.__showSandboxError = showError;
})();`;

function wrapSandboxDoc(theme: ResolvedTheme, style: string, body: string): string {
  const dark = theme === "dark";
  const vars = `--prism-bg:${dark ? "#0C0D10" : "#F8F6F3"};--prism-fg:${dark ? "#F5F6F8" : "#16181A"};--prism-err-bg:${dark ? "#1D2027" : "#FEF4F4"};--prism-err-fg:${dark ? "#F4787C" : "#D6363E"};`;
  return `<!doctype html>
<html data-prism-theme="${theme}" style="${vars}">
<head>
  <meta charset="utf-8" />
  ${PRISM_SANDBOX_BRIDGE_SCRIPT}
  <style>${style}</style>
</head>
<body>${body}</body>
</html>`;
}

export function buildArtifactSrcDoc(language: string, code: string, initialTheme: ResolvedTheme = "dark"): string {
  const lang = normLang(language);
  if (lang === "html" || lang === "htm") {
    if (/<html[\s>]/i.test(code)) return injectBridgeIntoFullHtml(code);
    return wrapSandboxDoc(
      initialTheme,
      "html, body { margin: 0; min-height: 100%; background: var(--prism-bg); color: var(--prism-fg); font-family: Instrument Sans, Inter, -apple-system, sans-serif; } body { padding: 20px; box-sizing: border-box; }",
      code,
    );
  }
  if (lang === "svg") {
    return wrapSandboxDoc(
      initialTheme,
      "html, body { margin: 0; height: 100%; background: var(--prism-bg); display: flex; align-items: center; justify-content: center; padding: 16px; box-sizing: border-box; } svg { max-width: 100%; max-height: 100%; }",
      code,
    );
  }

  let compiledJs = "";
  try {
    compiledJs = transform(preprocessReactModule(code), {
      transforms: ["typescript", "jsx"], jsxPragma: "React.createElement", jsxFragmentPragma: "React.Fragment", production: true,
    }).code.replace(/<\/script>/gi, "<\\/script>");
  } catch (err) {
    const msg = parseAppError(err).message;
    const escaped = msg.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const serialized = JSON.stringify(`JSX Compile Error:\n${msg}`).replace(/<\/script>/gi, "<\\/script>");
    return wrapSandboxDoc(
      initialTheme,
      "body { margin: 0; padding: 20px; background: var(--prism-bg); color: var(--prism-fg); font-family: JetBrains Mono, monospace; } .err { color: var(--prism-err-fg); background: var(--prism-err-bg); border: 1px solid rgba(214,54,62,0.35); padding: 14px; border-radius: 10px; font-size: 12px; white-space: pre-wrap; }",
      `<div class="err">JSX Compile Error:\n${escaped}</div><script>console.error(${serialized});</script>`,
    );
  }

  return wrapSandboxDoc(
    initialTheme,
    "* { box-sizing: border-box; } body { margin: 0; padding: 20px; background: var(--prism-bg); color: var(--prism-fg); font-family: Instrument Sans, Inter, -apple-system, sans-serif; } .err { color: var(--prism-err-fg); background: var(--prism-err-bg); border: 1px solid rgba(214,54,62,0.35); padding: 12px; border-radius: 8px; font-family: JetBrains Mono, monospace; font-size: 12px; white-space: pre-wrap; }",
    `<div id="app"></div>
  <script>${OFFLINE_REACT_RUNTIME}</script>
  <script>
    window.addEventListener("error", function(e) { window.__showSandboxError(e.error || e.message); });
    try {
      const { useState, useEffect, useMemo, useRef, useCallback, Fragment } = React;
      ${compiledJs}
      const Comp = typeof __DefaultExport__ !== "undefined" ? __DefaultExport__ : typeof App !== "undefined" ? App : typeof Component !== "undefined" ? Component : null;
      if (typeof Comp === "function") window.__mountOffline(Comp);
      else window.__showSandboxError("Export a default React component (or declare App / Component) to render live preview.");
    } catch (err) { window.__showSandboxError(err); }
  </script>`,
  );
}
