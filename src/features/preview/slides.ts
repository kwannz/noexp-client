/**
 * 职责：实现本地幻灯片大纲解析、16:9 Canvas 排版绘制及 HTML/PPTX/PDF 导出。
 * 边界与依赖：归属 `features/preview`；仅依赖 `@/core/errors`、`@/core/slideDrafts` 与按需动态加载的导出库。
 * 核心不变量：预览与 PDF 共享同一套字距换行绘制器；超出画布容量的页面严格报错拒绝，绝不静默裁切。
 */
import { LocalizedError } from "@/core/errors";
import type { SlideTheme } from "@/core/slideDrafts";

export type Slide = { title: string; body: string };
export interface SlideFonts { title: string; body: string; mono: string }

type Rgb = readonly [number, number, number];

const PALETTES: Record<SlideTheme, { background: Rgb; text: Rgb; accent: Rgb }> = {
  paper: { background: [248, 246, 243], text: [22, 24, 26], accent: [150, 72, 50] },
  ink: { background: [27, 27, 25], text: [236, 226, 221], accent: [214, 140, 108] },
};

const css = ([r, g, b]: Rgb) => `rgb(${r} ${g} ${b})`;
const hex = (rgb: Rgb) => rgb.map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase();

export const inkBackground = () => css(PALETTES.ink.background);

export function parseSlides(source: string): Slide[] {
  return source.replace(/\r\n?/g, "\n").split(/^[ \t]*---[ \t]*$/m)
    .map((part) => part.trim()).filter(Boolean).map((part) => {
      const [heading = "", ...lines] = part.split("\n");
      return { title: heading.replace(/^#{1,6}\s+/, "").trim(), body: lines.join("\n").trim() };
    });
}

export function readSlideFonts(root: Element): SlideFonts {
  const style = getComputedStyle(root);
  const read = (name: string) => {
    const value = style.getPropertyValue(name).trim();
    if (!value) throw new Error(`The font token ${name} is not defined`);
    return value;
  };
  return { title: read("--font-title"), body: read("--font-sans"), mono: read("--font-mono") };
}

const escapeText = (input: string) =>
  input.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export function slidesHtml(slides: Slide[], theme: SlideTheme, fonts: SlideFonts) {
  const { background, text, accent } = PALETTES[theme];
  const pages = slides.map((s, idx) =>
    `<section><small>${idx + 1} / ${slides.length}</small><h1>${escapeText(s.title)}</h1><p>${escapeText(s.body)}</p></section>`,
  ).join("\n");
  const style = [
    "*{box-sizing:border-box}html{scroll-snap-type:y proximity}",
    `body{margin:0;background:${css(background)};color:${css(text)};font:clamp(18px,2.4vw,40px)/1.4 ${fonts.body}}`,
    `section{min-height:100svh;padding:7vh 8vw;scroll-snap-align:start;border-top:5px solid ${css(accent)};overflow-wrap:anywhere}`,
    `small{color:${css(accent)};font:0.6em ${fonts.mono}}`,
    `h1{font-family:${fonts.title};font-size:1.9em;line-height:1.15;white-space:pre-wrap;margin:.8em 0 .5em}`,
    "p{white-space:pre-wrap;margin:0}@page{size:landscape;margin:0}",
    "@media print{section{min-height:0;break-before:page}section:first-child{break-before:auto}body{print-color-adjust:exact;font-size:16pt}}",
  ].join("");
  return `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">` +
    `<title>${escapeText(slides[0]?.title ?? "")}</title><style>${style}</style></head><body>${pages}</body></html>`;
}

const PAGE_W = 1440, PAGE_H = 810, MARGIN = 78, TEXT_W = PAGE_W - MARGIN * 2, TEXT_TOP = 175, TEXT_H = 595;

export async function paintSlide(
  canvas: HTMLCanvasElement, slide: Slide, theme: SlideTheme, fonts: SlideFonts, index: number, count: number,
): Promise<boolean> {
  const titleFont = (scale: number) => `600 ${Math.round(78 * scale)}px ${fonts.title}`;
  const bodyFont = (scale: number) => `${Math.round(41 * scale)}px ${fonts.body}`;
  await Promise.all([
    document.fonts.load(titleFont(1), slide.title || " "),
    document.fonts.load(bodyFont(1), slide.body || " "),
  ]);
  canvas.width = PAGE_W;
  canvas.height = PAGE_H;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("This device cannot draw on a 2D canvas");
  const { background, text, accent } = PALETTES[theme];
  ctx.fillStyle = css(background);
  ctx.fillRect(0, 0, PAGE_W, PAGE_H);
  ctx.fillStyle = css(accent);
  ctx.fillRect(MARGIN, 73, 45, 5);
  ctx.textBaseline = "alphabetic";
  ctx.font = `24px ${fonts.mono}`;
  ctx.fillText(`${index + 1} / ${count}`, MARGIN, 132);
  if (slide.title.length + slide.body.length > 12000) return false;
  const wrap = (value: string, font: string) => {
    ctx.font = font;
    const lines: string[] = [];
    for (const paragraph of value.split("\n")) {
      let line = "";
      for (const token of paragraph.match(/\s+|[^\s]+/gu) ?? []) {
        if (line && ctx.measureText(line + token).width > TEXT_W) { lines.push(line.trimEnd()); line = ""; }
        for (const char of token) {
          if (line && ctx.measureText(line + char).width > TEXT_W) { lines.push(line); line = ""; }
          line += char;
        }
      }
      lines.push(line.trimEnd());
    }
    return lines;
  };
  for (let scale = 1; scale >= 0.34; scale -= 0.06) {
    const headings = wrap(slide.title, titleFont(scale));
    const paragraphs = slide.body ? wrap(slide.body, bodyFont(scale)) : [];
    if (headings.length * 94 * scale + 30 + paragraphs.length * 59 * scale > TEXT_H) continue;
    let y = TEXT_TOP;
    ctx.textBaseline = "top";
    ctx.fillStyle = css(text);
    ctx.font = titleFont(scale);
    for (const line of headings) { ctx.fillText(line, MARGIN, y); y += 94 * scale; }
    ctx.font = bodyFont(scale);
    y += 30;
    for (const line of paragraphs) { ctx.fillText(line, MARGIN, y); y += 59 * scale; }
    return true;
  }
  return false;
}

export async function slidesPptx(slides: Slide[], theme: SlideTheme): Promise<Blob> {
  const { default: PptxGenJS } = await import("pptxgenjs");
  const deck = new PptxGenJS();
  deck.layout = "LAYOUT_WIDE";
  deck.title = slides[0]?.title ?? "";
  const { background, text, accent } = PALETTES[theme];
  slides.forEach((slide, index) => {
    const page = deck.addSlide();
    page.background = { color: hex(background) };
    page.addText(`${index + 1} / ${slides.length}`, { x: 0.72, y: 0.56, w: 4, h: 0.4, color: hex(accent), fontSize: 13 });
    page.addText(slide.title, { x: 0.72, y: 1.33, w: 11.9, h: 1.45, fontSize: 37, bold: true, color: hex(text), fit: "shrink", valign: "middle" });
    if (slide.body) page.addText(slide.body, { x: 0.72, y: 3, w: 11.9, h: 3.95, fontSize: 21, color: hex(text), fit: "shrink", valign: "top" });
  });
  const out = await deck.write({ outputType: "blob" });
  if (!(out instanceof Blob)) throw new Error("The PowerPoint writer did not return a file");
  return out;
}

export async function slidesPdf(
  slides: Slide[], theme: SlideTheme, fonts: SlideFonts, overflowMessage: (page: number) => string,
): Promise<Blob> {
  const { jsPDF } = await import("jspdf");
  const doc = new jsPDF({ orientation: "landscape", unit: "pt", format: [960, 540], compress: true });
  const canvas = document.createElement("canvas");
  for (const [index, slide] of slides.entries()) {
    if (!(await paintSlide(canvas, slide, theme, fonts, index, slides.length))) {
      throw new LocalizedError(overflowMessage(index + 1));
    }
    if (index) doc.addPage([960, 540], "landscape");
    doc.addImage(canvas.toDataURL("image/jpeg", 0.94), "JPEG", 0, 0, 960, 540);
  }
  return doc.output("blob");
}
