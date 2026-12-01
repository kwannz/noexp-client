// All three native clients use the same desktop crate and Vite application.
import { signingOverlay } from "./signing.mjs";
import { run } from "@tauri-apps/cli";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const clientsDir = fileURLToPath(new URL("./", import.meta.url));
const host = { darwin: "macos", linux: "linux", win32: "windows" }[process.platform];

function clientArgs(command, args) {
  const separator = args.indexOf("--");
  const flags = separator < 0 ? [...args] : args.slice(0, separator);
  const { tokens, values } = parseArgs({
    args: flags, strict: false, allowPositionals: true, tokens: true,
    options: { client: { type: "string" }, target: { type: "string", short: "t" } },
  });
  const target = values.target ?? process.env.CARGO_BUILD_TARGET;
  const platform = target
    ? [["darwin", "macos"], ["windows", "windows"], ["linux", "linux"]]
        .find(([component]) => target.split("-").includes(component))?.[1]
    : host;
  if (!platform) throw new Error(`Unsupported desktop target: ${target ?? process.platform}`);

  // Keep all Tauri and Cargo arguments, including positional arguments after "--".
  for (const token of tokens.reverse()) {
    if (token.kind !== "option" || token.name !== "client") continue;
    if (token.value !== platform) {
      throw new Error(`Requested ${token.value} client, but this build targets ${platform}.`);
    }
    flags.splice(token.index, token.inlineValue ? 1 : 2);
  }

  const clientDir = path.join(clientsDir, platform);
  process.env.CARGO_TARGET_DIR ??= path.join(clientDir, "target");
  const signing = command === "dev" ? undefined : signingOverlay(process.env);
  return [command, "--config", path.join(clientDir, "bundle.json"), ...flags,
    ...(signing ? ["--config", JSON.stringify(signing)] : []),
    ...(separator < 0 ? [] : args.slice(separator))];
}

try {
  const [command, ...args] = process.argv.slice(2);
  // Tauri build accepts a key path or its contents; the signer distinguishes these.
  const privateKey = process.env.TAURI_SIGNING_PRIVATE_KEY;
  if (command === "signer" && args[0] === "sign" && privateKey && path.isAbsolute(privateKey)) {
    process.env.TAURI_SIGNING_PRIVATE_KEY_PATH = privateKey;
    delete process.env.TAURI_SIGNING_PRIVATE_KEY;
  }
  const argv = ["dev", "build", "bundle"].includes(command)
    ? clientArgs(command, args)
    : process.argv.slice(2);
  process.chdir(path.resolve(clientsDir, "../crates/desktop"));
  await run(argv, "pnpm tauri");
} catch (error) {
  process.stderr.write(`${error.message}\n`);
  process.exitCode = 1;
}
