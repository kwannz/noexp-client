/**
 * Part of check #7 (FE-STATE-05 / XC-09): a caught error is never turned into text by hand.
 * The desktop shell's command rejections used to be plain objects, so `String(err)` showed
 * "[object Object]"; any hand-made text also skips the coded, localized explanation. Failures are
 * kept as they are and presented through `describeAppError` (or logged through the client log).
 *
 * Flags `String(x)`, `` `${x}` `` and `x.toString()` where `x` is a caught error: a name bound by
 * `catch (x)` or by a `.catch(...)` / rejection callback parameter in the same file, or one of the
 * names errors are conventionally given (err, error, e, ex, exception, rejection).
 * Reading a field (`err.message`) is not flagged; turning the error object itself into text is.
 *
 * Works on code whose comments and string contents are already blanked (`maskTsNonCode` in
 * check.mjs); template interpolations stay code, so `${err}` is still seen.
 */

const CONVENTIONAL = ["err", "error", "e", "ex", "exception", "rejection"];

const IDENT = String.raw`[A-Za-z_$][\w$]*`;

/** Names this file binds to caught errors: `catch (x)`, `.catch((x) =>`, `.catch(x =>`, `.catch(function (x)`. */
function caughtNames(maskedCode) {
  const names = new Set(CONVENTIONAL);
  const patterns = [
    new RegExp(String.raw`\bcatch\s*\(\s*(${IDENT})`, "g"),
    new RegExp(String.raw`\.catch\s*\(\s*(?:async\s+)?\(?\s*(${IDENT})`, "g"),
    new RegExp(String.raw`\.catch\s*\(\s*(?:async\s+)?function\s*[\w$]*\s*\(\s*(${IDENT})`, "g"),
  ];
  for (const pattern of patterns) {
    for (const match of maskedCode.matchAll(pattern)) {
      if (match[1] !== "function" && match[1] !== "async") names.add(match[1]);
    }
  }
  return [...names];
}

/** Returns the 1-based line of every hand-made stringification of a caught error in `maskedCode`. */
export function findErrorStringification(maskedCode) {
  const names = caughtNames(maskedCode).map((name) => name.replace(/\$/g, "\\$")).join("|");
  const subject = String.raw`(?<![\w$.])(?:${names})(?![\w$])`;
  const forms = new RegExp(
    [
      String.raw`\bString\s*\(\s*${subject}\s*\)`,
      String.raw`\$\{\s*${subject}\s*\}`,
      String.raw`${subject}\s*\??\.\s*toString\s*\(\s*\)`,
    ].join("|"),
    "g",
  );
  const lines = new Set();
  for (const match of maskedCode.matchAll(forms)) {
    lines.add(maskedCode.slice(0, match.index).split("\n").length);
  }
  return [...lines].sort((a, b) => a - b);
}
