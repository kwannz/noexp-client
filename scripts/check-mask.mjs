/**
 * 职责：提供 TypeScript 与 Rust 源码的单趟词法遮罩函数，供静态检查消除注释、字符串及正则字面量干扰。
 * 边界与依赖：无外部依赖，纯函数模块，供 `scripts/check.mjs`、`scripts/check-exports.mjs` 与 `scripts/check-secrets.mjs` 复用。
 * 核心不变量/约束：所有遮罩函数严格保持输入输出字节/字符长度与换行符位置完全一致，确保行号映射零漂移。
 */

const REGEX_PRECEDING_CHARS = new Set([..."(,=:[!&|?{};+-*%<>~^"]);
const REGEX_PRECEDING_WORDS = /\b(?:return|typeof|case|do|else|in|of|void|yield|await|delete|throw|new)$/;

/**
 * Blanks out comments, string literals, the literal parts of template strings and
 * regex literals in TS/TSX source, keeping `${...}` expressions and every newline,
 * so line-based scans see only executable code.
 */
export function maskTsNonCode(text) {
  const out = text.split("");
  const blank = (i) => {
    if (out[i] !== "\n") out[i] = " ";
  };
  const templateDepths = [];
  let mode = "code";
  let lastSignificant = "";
  let lastWordEnd = "";
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    const next = text[i + 1];
    if (mode === "line-comment") {
      if (ch === "\n") mode = "code";
      else blank(i);
      continue;
    }
    if (mode === "block-comment") {
      if (ch === "*" && next === "/") {
        blank(i);
        blank(i + 1);
        i += 1;
        mode = "code";
      } else {
        blank(i);
      }
      continue;
    }
    if (mode === "'" || mode === '"') {
      if (ch === "\n") {
        mode = "code";
      } else if (ch === "\\") {
        blank(i);
        blank(i + 1);
        i += 1;
      } else if (ch === mode) {
        mode = "code";
        lastSignificant = ch;
        lastWordEnd = "";
      } else {
        blank(i);
      }
      continue;
    }
    if (mode === "regex" || mode === "regex-class") {
      if (ch === "\n") {
        mode = "code";
      } else if (ch === "\\") {
        blank(i);
        blank(i + 1);
        i += 1;
      } else if (mode === "regex" && ch === "/") {
        mode = "code";
        lastSignificant = ch;
        lastWordEnd = "";
      } else {
        if (ch === "[") mode = "regex-class";
        else if (ch === "]" && mode === "regex-class") mode = "regex";
        blank(i);
      }
      continue;
    }
    if (mode === "template") {
      if (ch === "\\") {
        blank(i);
        blank(i + 1);
        i += 1;
      } else if (ch === "`") {
        mode = "code";
        lastSignificant = ch;
        lastWordEnd = "";
      } else if (ch === "$" && next === "{") {
        templateDepths.push(0);
        i += 1;
        mode = "code";
        lastSignificant = "{";
        lastWordEnd = "";
      } else {
        blank(i);
      }
      continue;
    }
    if (ch === "/" && next === "/") {
      mode = "line-comment";
      blank(i);
      continue;
    }
    if (ch === "/" && next === "*") {
      mode = "block-comment";
      blank(i);
      continue;
    }
    if (ch === "'" || ch === '"') {
      mode = ch;
      continue;
    }
    if (ch === "`") {
      mode = "template";
      continue;
    }
    if (ch === "/") {
      const startsRegex =
        lastSignificant === "" ||
        REGEX_PRECEDING_CHARS.has(lastSignificant) ||
        REGEX_PRECEDING_WORDS.test(lastWordEnd);
      if (startsRegex) {
        mode = "regex";
        continue;
      }
    }
    if (templateDepths.length > 0) {
      if (ch === "{") {
        templateDepths[templateDepths.length - 1] += 1;
      } else if (ch === "}") {
        if (templateDepths[templateDepths.length - 1] === 0) {
          templateDepths.pop();
          mode = "template";
          continue;
        }
        templateDepths[templateDepths.length - 1] -= 1;
      }
    }
    if (!/\s/.test(ch)) {
      lastSignificant = ch;
      lastWordEnd = /[A-Za-z0-9_$]/.test(ch) ? lastWordEnd + ch : "";
    }
  }
  return out.join("");
}

function blankNonNewlines(text) {
  return text.replace(/[^\n]/g, " ");
}

// Blanks out Rust line and nested block comments as well as contents of normal, byte,
// raw (`r#"..."#`, `br#"..."#`) strings and char literals, keeping exact offsets and newlines.
export function maskRustCode(source) {
  const n = source.length;
  const parts = [];
  let i = 0;
  let plainStart = 0;

  const flushPlain = (end) => {
    if (end > plainStart) parts.push(source.slice(plainStart, end));
  };

  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];

    if (ch === "/" && next === "/") {
      flushPlain(i);
      const nl = source.indexOf("\n", i + 2);
      const stop = nl === -1 ? n : nl;
      parts.push(" ".repeat(stop - i));
      i = stop;
      plainStart = i;
      continue;
    }

    if (ch === "/" && next === "*") {
      flushPlain(i);
      let depth = 1;
      let j = i + 2;
      while (j < n && depth > 0) {
        if (source[j] === "/" && source[j + 1] === "*") {
          depth += 1;
          j += 2;
        } else if (source[j] === "*" && source[j + 1] === "/") {
          depth -= 1;
          j += 2;
        } else {
          j += 1;
        }
      }
      parts.push(blankNonNewlines(source.slice(i, j)));
      i = j;
      plainStart = i;
      continue;
    }

    // Raw string (`r#"..."#`) or byte raw string (`br#"..."#`).
    if (
      (ch === "r" || (ch === "b" && next === "r")) &&
      !/\w/.test(source[i - 1] ?? "")
    ) {
      const raw = /^(?:b?r)(#*)"/.exec(source.slice(i, i + 64));
      if (raw) {
        flushPlain(i);
        const close = `"${raw[1]}`;
        const end = source.indexOf(close, i + raw[0].length);
        const stop = end === -1 ? n : end + close.length;
        const body = source.slice(i, stop);
        parts.push(raw[0] + blankNonNewlines(body.slice(raw[0].length, -close.length)) + close);
        i = stop;
        plainStart = i;
        continue;
      }
    }

    // Normal or byte string literal (`"..."` / `b"..."`).
    if (ch === '"') {
      flushPlain(i);
      let j = i + 1;
      while (j < n && source[j] !== '"') {
        j += source[j] === "\\" ? 2 : 1;
      }
      const stop = Math.min(n, j + 1);
      const body = source.slice(i, stop);
      const closed = stop > i + 1 && source[stop - 1] === '"';
      parts.push(
        closed
          ? `"${blankNonNewlines(body.slice(1, -1))}"`
          : `"${blankNonNewlines(body.slice(1))}`,
      );
      i = stop;
      plainStart = i;
      continue;
    }

    // Char or byte char literal (`'a'`, `'\n'`, `'\u{1F600}'`), avoiding lifetime `'a`.
    if (ch === "'") {
      const charLit = /^'(?:\\u\{[0-9a-fA-F_]+\}|\\x[0-9a-fA-F]{2}|\\.|[^\\'\n])'/.exec(
        source.slice(i, i + 18),
      );
      if (charLit) {
        flushPlain(i);
        parts.push(`'${blankNonNewlines(charLit[0].slice(1, -1))}'`);
        i += charLit[0].length;
        plainStart = i;
        continue;
      }
    }

    i += 1;
  }

  flushPlain(n);
  return parts.join("");
}
