// All three native clients use the same desktop crate and Vite application.
import { clientArgs } from "./build-args.mjs";
import { run } from "@tauri-apps/cli";
import path from "node:path";
import { fileURLToPath } from "node:url";

const clientsDir = fileURLToPath(new URL("./", import.meta.url));

try {
  const [command, ...args] = process.argv.slice(2);
  // Tauri build accepts a key path or its contents; the signer distinguishes these.
  const privateKey = process.env.TAURI_SIGNING_PRIVATE_KEY;
  if (command === "signer" && args[0] === "sign" && privateKey && path.isAbsolute(privateKey)) {
    process.env.TAURI_SIGNING_PRIVATE_KEY_PATH = privateKey;
    delete process.env.TAURI_SIGNING_PRIVATE_KEY;
  }
  const argv = ["dev", "build", "bundle"].includes(command)
    ? clientArgs(command, args, process.env)
    : process.argv.slice(2);
  process.chdir(path.resolve(clientsDir, "../crates/desktop"));
  await run(argv, "pnpm tauri");
} catch (error) {
  process.stderr.write(`${error.message}\n`);
  process.exitCode = 1;
}
