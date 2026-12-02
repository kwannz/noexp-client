// Tauri arguments for one desktop client build. desktop.mjs is the only caller.
import { signingOverlay } from "./signing.mjs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const clientsDir = fileURLToPath(new URL("./", import.meta.url));
const host = { darwin: "macos", linux: "linux", win32: "windows" }[process.platform];

// A gray build (ADR-016) talks to the gray gateway. It must never carry updater artifacts signed
// with the official update key, or official installs would accept it as an update.
function requestsGray(values) {
  if (values["all-features"]) return true;
  const features = (values.features ?? []).flatMap(list => list.split(/[\s,]+/));
  return features.some(name => name === "gray" || name.endsWith("/gray") || name.endsWith("gray-gateway"))
    || (values.config ?? []).some(config => config.includes("gray"));
}

export function clientArgs(command, args, env) {
  const separator = args.indexOf("--");
  const flags = separator < 0 ? [...args] : args.slice(0, separator);
  const { tokens, values } = parseArgs({
    args: flags, strict: false, allowPositionals: true, tokens: true,
    options: {
      client: { type: "string" }, target: { type: "string", short: "t" },
      features: { type: "string", short: "f", multiple: true }, "all-features": { type: "boolean" },
      config: { type: "string", short: "c", multiple: true },
    },
  });
  const target = values.target ?? env.CARGO_BUILD_TARGET;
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
  env.CARGO_TARGET_DIR ??= path.join(clientDir, "target");
  // Last --config wins: a gray build ends with updater artifacts off, whatever signing env is set.
  const overlay = command === "dev" ? undefined
    : requestsGray(values) ? { bundle: { createUpdaterArtifacts: false } }
    : signingOverlay(env);
  return [command, "--config", path.join(clientDir, "bundle.json"), ...flags,
    ...(overlay ? ["--config", JSON.stringify(overlay)] : []),
    ...(separator < 0 ? [] : args.slice(separator))];
}
