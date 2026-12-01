import { spawn } from "node:child_process";

const child = spawn("cargo", ["test", "--workspace", "--locked", ...process.argv.slice(2)], {
  stdio: "inherit",
  env: { ...process.env, NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
});
child.on("error", (error) => { console.error(error.message); process.exitCode = 1; });
child.on("exit", (code) => { process.exitCode = code ?? 1; });
