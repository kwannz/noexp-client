import { spawn } from "node:child_process";

// The workspace suite, then the crates whose behaviour the gray gateway changes, compiled with the
// gray feature (NC-CL-01 / ADR-016), so both builds are exercised by the same tests.
const runs = [
  ["test", "--workspace", "--locked", "--features", "net/test-gateway", ...process.argv.slice(2)],
  ["test", "-p", "store", "-p", "net", "--locked", "--features", "kernel/gray-gateway,net/test-gateway", ...process.argv.slice(2)],
];

function cargo(args) {
  return new Promise((resolve) => {
    const child = spawn("cargo", args, {
      stdio: "inherit",
      env: { ...process.env, NOEXP_TEST_MODE: "1", NOEXP_SECRET_BACKEND: "file" },
    });
    child.on("error", (error) => { console.error(error.message); resolve(1); });
    child.on("exit", (code) => resolve(code ?? 1));
  });
}

for (const args of runs) {
  const code = await cargo(args);
  if (code !== 0) {
    process.exitCode = code;
    break;
  }
}
