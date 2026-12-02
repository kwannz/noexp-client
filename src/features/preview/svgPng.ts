// CREAO-13: an SVG artifact is exported to a PNG on this device. The SVG is decoded as an image (so its
// scripts never run and it cannot load anything), drawn on a transparent canvas and encoded by the browser.
import type { TranslateFn } from "@/core/i18n";
import { LocalizedError } from "@/core/errors";

const SVG_NS = "http://www.w3.org/2000/svg";
/** The longest side of an exported PNG, in pixels; larger artwork is scaled down with its aspect kept. */
const MAX_SIDE = 4096;
// A browser draws an SVG without any size at the default size of a replaced element.
const DEFAULT_SIZE: [number, number] = [300, 150];

/** A plain number or a number of `px`; any other length (%, cm, em…) does not give a pixel size. */
function pixels(raw: string | null): number {
  return raw && /^\s*\d+(?:\.\d+)?(?:px)?\s*$/i.test(raw) ? parseFloat(raw) : 0;
}

function outputSize(width: number, height: number): [number, number] {
  const scale = Math.min(1, MAX_SIDE / Math.max(width, height));
  return [Math.max(1, Math.round(width * scale)), Math.max(1, Math.round(height * scale))];
}

export async function renderSvgPng(source: string, t: TranslateFn): Promise<Blob> {
  const doc = new DOMParser().parseFromString(source, "image/svg+xml");
  const root = doc.documentElement;
  if (root.localName !== "svg" || root.namespaceURI !== SVG_NS || doc.getElementsByTagName("parsererror").length) {
    throw new LocalizedError(t("studio.pngInvalidSvg"));
  }
  const svg = root as unknown as SVGSVGElement;
  const view = svg.viewBox.baseVal;
  const hasView = svg.hasAttribute("viewBox") && view.width > 0 && view.height > 0;
  let width = pixels(svg.getAttribute("width"));
  let height = pixels(svg.getAttribute("height"));
  if (hasView) {
    width ||= height ? (height * view.width) / view.height : view.width;
    height ||= (width * view.height) / view.width;
  }
  if (!width || !height) [width, height] = DEFAULT_SIZE;
  const size = outputSize(width, height);
  // The viewBox keeps the artwork's coordinates when the width and height are replaced by the output size.
  if (!hasView) svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
  svg.setAttribute("width", String(size[0]));
  svg.setAttribute("height", String(size[1]));

  const url = URL.createObjectURL(new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" }));
  try {
    const image = new Image();
    await new Promise<void>((resolve, reject) => {
      image.onload = () => resolve();
      image.onerror = () => reject(new LocalizedError(t("studio.pngDecodeFailed")));
      image.src = url;
    });
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = size;
    const context = canvas.getContext("2d");
    if (!context) throw new LocalizedError(t("studio.pngEncodeFailed"));
    context.drawImage(image, 0, 0, size[0], size[1]);
    return await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new LocalizedError(t("studio.pngEncodeFailed")))), "image/png"));
  } finally {
    URL.revokeObjectURL(url);
  }
}
