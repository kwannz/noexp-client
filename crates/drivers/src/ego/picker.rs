//! M18 R8 Element Picker for `ego-browser` (`page.evaluate` + `page.screenshot({ clip })`).
//!
//! Injects a non-destructive hover/click overlay in the active Ego Lite page, captures:
//! - CSS selector, tag, bounded attributes, `outerHTML <= 2 KiB` (2048 bytes UTF-8 safe),
//! - ~10 computed style properties, CSS-pixel bounding `rect`, and cropped PNG screenshot,
//! - and formats the result as an `<untrusted_element>...</untrusted_element>` quote block.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ego::script::{parse_sentinel_json, RESULT_SENTINEL};
use kernel::AppResult;

/// Maximum UTF-8 byte size allowed for `outerHtml` per M18 R8 (`<= 2 KiB`).
pub const MAX_PICKED_OUTER_HTML_BYTES: usize = 2048;

/// Re-exported canonical ego-browser sentinel used by the element picker script.
pub const PICKER_SENTINEL: &str = RESULT_SENTINEL;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PickedElementRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPickedElementOutput {
    #[serde(default)]
    cancelled: bool,
    #[serde(default)]
    selector: String,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    attributes: BTreeMap<String, String>,
    #[serde(default)]
    outer_html: String,
    #[serde(default)]
    computed_styles: BTreeMap<String, String>,
    #[serde(default)]
    rect: Option<PickedElementRect>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    screenshot_base64: Option<String>,
}

/// Truncates `text` to at most `max_bytes` UTF-8 bytes without splitting multi-byte code points.
pub fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Builds the `ego-browser nodejs` script (v2.2.1 API) that injects an interactive hover/click
/// picker via `page.evaluate(...)`, removes the overlay cleanly on click or Escape, and captures a
/// cropped PNG screenshot of the picked element via `page.screenshot({ path, clip })`.
pub fn build_pick_element_script(
    ego_task_space_id: i64,
    preferred_page_label: &str,
    screenshot_path: &Path,
) -> String {
    let shot_json = match serde_json::to_string(&screenshot_path.to_string_lossy().as_ref()) {
        Ok(s) => s,
        Err(_) => "\"\"".to_string(),
    };
    let label_json = match serde_json::to_string(preferred_page_label) {
        Ok(s) => s,
        Err(_) => "\"p1\"".to_string(),
    };
    format!(
        r###"(async () => {{
  const fs = require("fs").promises;
  const __shotPath = {shot_json};
  const __preferredPageLabel = {label_json};
  const __existing = await listTaskSpaces();
  const __meta = Array.isArray(__existing) ? __existing.find((s) => s.id === {ego_task_space_id}) : null;
  const task = __meta && __meta.ownership === "agent"
    ? await taskSpace({ego_task_space_id})
    : (__meta && __meta.ownership === "agentDelegatedToUser"
        ? await takeOverTaskSpace({ego_task_space_id})
        : await claimTaskSpace({ego_task_space_id}));
  const managedPages = await task.pages();
  let page = managedPages.find((p) => p.label === __preferredPageLabel) ?? managedPages[0];
  if (!page) {{
    const tabs = await task.tabs();
    if (!Array.isArray(tabs) || tabs.length === 0) {{
      throw new Error("No open tab in browser space {ego_task_space_id}");
    }}
    page = await task.adopt(tabs[0].page);
  }}
  const picked = await page.evaluate(() => new Promise((resolve) => {{
    const PICKER_ATTR = "data-noexp-picker-overlay";
    const overlay = document.createElement("div");
    overlay.setAttribute(PICKER_ATTR, "1");
    overlay.style.cssText = "position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #2563eb;background:rgba(37,99,235,0.12);border-radius:3px;transition:all 40ms ease;top:0;left:0;width:0;height:0;";
    const badge = document.createElement("div");
    badge.setAttribute(PICKER_ATTR, "1");
    badge.style.cssText = "position:fixed;pointer-events:none;z-index:2147483647;background:#1e293b;color:#f8fafc;font:11px/1.3 monospace;padding:2px 6px;border-radius:3px;top:6px;left:6px;";
    badge.textContent = "Click element to quote (Esc to cancel)";
    document.documentElement.appendChild(overlay);
    document.documentElement.appendChild(badge);

    const buildSelector = (el) => {{
      if (el.id) return "#" + CSS.escape(el.id);
      const parts = [];
      let cur = el;
      let depth = 0;
      while (cur && cur.nodeType === 1 && depth < 6) {{
        let seg = cur.tagName.toLowerCase();
        if (cur.id) {{
          parts.unshift("#" + CSS.escape(cur.id));
          break;
        }}
        const cls = typeof cur.className === "string"
          ? cur.className.trim().split(/\s+/).filter(Boolean).slice(0, 2)
          : [];
        if (cls.length) seg += "." + cls.map((c) => CSS.escape(c)).join(".");
        const parent = cur.parentElement;
        if (parent) {{
          const siblings = Array.from(parent.children).filter((s) => s.tagName === cur.tagName);
          if (siblings.length > 1) {{
            seg += ":nth-of-type(" + (siblings.indexOf(cur) + 1) + ")";
          }}
        }}
        parts.unshift(seg);
        cur = parent;
        depth += 1;
      }}
      return parts.join(" > ");
    }};

    const cleanup = () => {{
      document.removeEventListener("mousemove", onMove, true);
      document.removeEventListener("click", onClick, true);
      document.removeEventListener("keydown", onKey, true);
      overlay.remove();
      badge.remove();
    }};

    const onMove = (e) => {{
      const el = document.elementFromPoint(e.clientX, e.clientY);
      if (!el || el.getAttribute(PICKER_ATTR)) return;
      const r = el.getBoundingClientRect();
      overlay.style.left = r.left + "px";
      overlay.style.top = r.top + "px";
      overlay.style.width = Math.max(0, r.width) + "px";
      overlay.style.height = Math.max(0, r.height) + "px";
      badge.textContent = el.tagName.toLowerCase() + (el.id ? "#" + el.id : "") + " (" + Math.round(r.width) + "x" + Math.round(r.height) + ")";
    }};

    const onKey = (e) => {{
      if (e.key === "Escape") {{
        e.preventDefault();
        e.stopPropagation();
        cleanup();
        resolve({{ cancelled: true, url: location.href, title: document.title }});
      }}
    }};

    const onClick = (e) => {{
      e.preventDefault();
      e.stopPropagation();
      const el = document.elementFromPoint(e.clientX, e.clientY);
      cleanup();
      if (!el) {{
        resolve({{ cancelled: true, url: location.href, title: document.title }});
        return;
      }}
      const r = el.getBoundingClientRect();
      const cs = window.getComputedStyle(el);
      const attrs = {{}};
      for (const a of Array.from(el.attributes).slice(0, 20)) {{
        attrs[a.name] = String(a.value || "").slice(0, 200);
      }}
      const enc = new TextEncoder();
      let outerHtml = String(el.outerHTML || "");
      while (enc.encode(outerHtml).length > {max_bytes}) {{
        outerHtml = outerHtml.slice(0, Math.max(0, Math.floor(outerHtml.length * 0.85)));
      }}
      resolve({{
        cancelled: false,
        selector: buildSelector(el),
        tag: el.tagName.toLowerCase(),
        attributes: attrs,
        outerHtml,
        computedStyles: {{
          display: cs.display,
          position: cs.position,
          color: cs.color,
          backgroundColor: cs.backgroundColor,
          fontSize: cs.fontSize,
          fontFamily: cs.fontFamily,
          fontWeight: cs.fontWeight,
          margin: cs.margin,
          padding: cs.padding,
          borderRadius: cs.borderRadius
        }},
        rect: {{
          x: Math.max(0, Math.round(r.x)),
          y: Math.max(0, Math.round(r.y)),
          width: Math.max(1, Math.round(r.width)),
          height: Math.max(1, Math.round(r.height))
        }},
        url: location.href,
        title: document.title
      }});
    }};

    document.addEventListener("mousemove", onMove, true);
    document.addEventListener("click", onClick, true);
    document.addEventListener("keydown", onKey, true);
  }}));

  let screenshotBase64 = null;
  if (picked && !picked.cancelled && picked.rect && picked.rect.width > 0 && picked.rect.height > 0 && __shotPath) {{
    try {{
      await page.screenshot({{
        path: __shotPath,
        clip: {{
          x: picked.rect.x,
          y: picked.rect.y,
          width: picked.rect.width,
          height: picked.rect.height
        }}
      }});
      screenshotBase64 = (await fs.readFile(__shotPath)).toString("base64");
      await fs.unlink(__shotPath).catch(() => {{}});
    }} catch (err) {{
      console.error("[noexp-picker] cropped screenshot failed:", String(err));
    }}
  }}
  console.log("{sentinel}" + JSON.stringify({{ ...picked, screenshotBase64 }}));
}})().catch((err) => {{
  console.error(err && err.stack ? err.stack : String(err));
  process.exit(1);
}});
"###,
        shot_json = shot_json,
        label_json = label_json,
        ego_task_space_id = ego_task_space_id,
        max_bytes = MAX_PICKED_OUTER_HTML_BYTES,
        sentinel = PICKER_SENTINEL,
    )
}

/// Escapes all boundary / prompt-injection delimiter tags (`<untrusted_*`, `</untrusted_*`,
/// `<system*`, `</system*`) case-insensitively across the entire untrusted element body so
/// neither `outerHTML` nor `url`/`selector`/`tag`/`computedStyles` can forge or break out of
/// `<untrusted_element>...</untrusted_element>` (M18 R8).
fn escape_untrusted_element_body(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let prefixes: [&[u8]; 4] = [b"<untrusted_", b"</untrusted_", b"<system", b"</system"];
    let mut out = String::with_capacity(input.len() + 16);
    let mut i = 0;
    while i < input.len() {
        let rest = &bytes[i..];
        let matched = prefixes.iter().any(|p| rest.starts_with(p));
        if matched {
            out.push_str("&lt;");
            i += 1;
        } else {
            let Some(ch) = input[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Formats picked element metadata into a safe `<untrusted_element>...</untrusted_element>` quote
/// block, escaping all untrusted/system delimiter tags case-insensitively across the entire inner body.
pub fn format_untrusted_element_quote(
    url: &str,
    selector: &str,
    tag: &str,
    rect: Option<&PickedElementRect>,
    computed_styles: &BTreeMap<String, String>,
    outer_html: &str,
) -> String {
    let clipped_html = truncate_utf8_bytes(outer_html, MAX_PICKED_OUTER_HTML_BYTES);
    let rect_line = match rect {
        Some(r) => format!(
            "x={}, y={}, width={}, height={}",
            r.x, r.y, r.width, r.height
        ),
        None => "unknown".to_string(),
    };
    let styles_line = computed_styles
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");
    let raw_body = format!(
        "url: {url}\nselector: {selector}\ntag: {tag}\nrect: {rect_line}\nstyles: {styles_line}\nouterHTML:\n{clipped_html}"
    );
    let safe_body = escape_untrusted_element_body(&raw_body);
    format!("<untrusted_element>\n{safe_body}\n</untrusted_element>")
}

/// Parses the stdout sentinel + optional cropped PNG base64 from `build_pick_element_script`
/// into the canonical R8 JSON payload returned to the Composer UI.
pub fn parse_picked_element_output(stdout: &str) -> AppResult<Value> {
    let raw: RawPickedElementOutput = parse_sentinel_json(stdout)?;
    if raw.cancelled {
        return Ok(json!({
            "cancelled": true,
            "url": raw.url,
            "title": raw.title,
        }));
    }
    let outer_html = truncate_utf8_bytes(&raw.outer_html, MAX_PICKED_OUTER_HTML_BYTES);
    let screenshot_base64: Option<String> = raw
        .screenshot_base64
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let untrusted_quote = format_untrusted_element_quote(
        &raw.url,
        &raw.selector,
        &raw.tag,
        raw.rect.as_ref(),
        &raw.computed_styles,
        &outer_html,
    );

    Ok(json!({
        "cancelled": false,
        "selector": raw.selector,
        "tag": raw.tag,
        "attributes": raw.attributes,
        "outerHtml": outer_html,
        "computedStyles": raw.computed_styles,
        "rect": raw.rect,
        "url": raw.url,
        "title": raw.title,
        "screenshotBase64": screenshot_base64,
        "untrustedQuote": untrusted_quote,
    }))
}
