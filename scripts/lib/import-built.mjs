// The one rule for importing a module that tests and the bench bundle to disk at run time.
//
// A bare absolute path is not an import specifier on Windows (`C:\...`), and on every OS a
// `#` or `%` in the path is read as URL syntax. The file URL is built by Node instead, and a
// per-process generation number makes a rebuilt file at the same path load fresh.
import { pathToFileURL } from "node:url";

let generation = 0;

export function importBuiltFile(filename) {
  const url = pathToFileURL(filename);
  url.searchParams.set("build", String(++generation));
  return import(url.href);
}
