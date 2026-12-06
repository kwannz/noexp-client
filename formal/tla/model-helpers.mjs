// Shared assertions for the executable mirrors. These do not parse or execute TLA+.
function canonicalJson(v) {
  if (Array.isArray(v)) return `[${v.map(canonicalJson).join(",")}]`;
  if (v && typeof v === "object") {
    const keys = Object.keys(v).sort();
    return `{${keys.map((k) => `${JSON.stringify(k)}:${canonicalJson(v[k])}`).join(",")}}`;
  }
  return JSON.stringify(v);
}

export const deepEqual = (a, b) => canonicalJson(a) === canonicalJson(b);
export function assertCond(cond, msg) {
  if (!cond) throw new Error(msg);
}
export function appendBounded(ring, item, cap) {
  const next = ring.length >= cap ? ring.slice(1) : ring.slice();
  next.push(item);
  return next;
}
