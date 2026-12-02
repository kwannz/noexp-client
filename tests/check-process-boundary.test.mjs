import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { checkCrateDependencies } from "../scripts/check.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");

/** A real cargo workspace under `root/crates/<name>`; `crates` maps each member to the manifest text after `[package]`. */
async function writeCargoWorkspace(root, crates) {
  const names = Object.keys(crates);
  await writeFile(
    path.join(root, "Cargo.toml"),
    `[workspace]\nresolver = "2"\nmembers = [${names.map((n) => `"crates/${n}"`).join(", ")}]\n`,
  );
  for (const name of names) {
    await mkdir(path.join(root, "crates", name, "src"), { recursive: true });
    await writeFile(
      path.join(root, "crates", name, "Cargo.toml"),
      `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n${crates[name]}`,
    );
    await writeFile(path.join(root, "crates", name, "src", "lib.rs"), "", { flag: "a" });
  }
}

test("[INFRA-06] crate-deps lets only crates/drivers/src/process.rs start child processes in drivers, and the terminal only through sandbox.rs", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-process-boundary-"));
  try {
    await writeCargoWorkspace(tmp, { kernel: "", drivers: `\n[dependencies]\nkernel = { path = "../kernel" }\n` });
    const src = path.join(tmp, "crates", "drivers", "src");
    await mkdir(path.join(src, "terminal"), { recursive: true });
    await mkdir(path.join(src, "ssh", "tests"), { recursive: true });
    await writeFile(
      path.join(src, "process.rs"),
      `pub(crate) fn spawn() { let _c = std::process::Command::new("sh"); let _t = tokio::process::Command::new("sh"); }\n`,
    );
    await writeFile(path.join(src, "terminal", "sandbox.rs"), "fn spawn_child() { let _c = process::spawn(spec); }\n");
    await writeFile(path.join(src, "terminal", "mod.rs"), "// Command::new( in a comment is fine\n");
    await writeFile(path.join(src, "ssh", "tests", "mod.rs"), `fn t() { let _c = std::process::Command::new("ssh-keygen"); }\n`);
    await writeFile(path.join(src, "ssh", "tests.rs"), `fn t() { let _c = std::process::Command::new("kill"); }\n`);
    await writeFile(
      path.join(src, "ssh", "client.rs"),
      `pub fn ok() {}\n#[cfg(test)]\nmod tests {\n    fn t() { let _c = std::process::Command::new("ssh"); }\n}\n`,
    );
    const allowed = await checkCrateDependencies(tmp);
    assert.deepEqual(allowed.findings, [], "process.rs, test code, comments and one sandbox spawn pass");

    await writeFile(path.join(src, "git.rs"), `\nfn run() { let _c = tokio::process::Command::new("git"); }\n`);
    await writeFile(path.join(src, "ssh", "keys.rs"), "use std::process::Command as StdCommand;\nfn k() { StdCommand::new(\"ssh-keygen\"); }\n");
    await writeFile(path.join(src, "terminal", "mod.rs"), "fn kill() { let _o = process::run(spec, limits); }\n");
    const blocked = await checkCrateDependencies(tmp);
    assert.deepEqual(
      blocked.findings.map((f) => `${f.file}:${f.line}`).sort(),
      [
        "crates/drivers/src/git.rs:2",
        "crates/drivers/src/ssh/keys.rs:1",
        "crates/drivers/src/ssh/keys.rs:2",
        "crates/drivers/src/terminal/mod.rs:1",
      ],
    );
    for (const finding of blocked.findings.filter((f) => !f.file.includes("terminal"))) {
      assert.match(finding.message, /child processes are started only in crates\/drivers\/src\/process\.rs \(INFRA-06\)/);
    }
    assert.match(
      blocked.findings.find((f) => f.file.includes("terminal")).message,
      /terminal command spawn outside sandbox\.rs::spawn_sandboxed/,
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (error) => error.code === 1 && /crates\/drivers\/src\/git\.rs:2 .*INFRA-06/.test(error.stdout),
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[INFRA-06] crate-deps catches multi-line process Command imports and aliases, and fails when process.rs is missing", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-process-imports-"));
  try {
    await writeCargoWorkspace(tmp, {
      kernel: "",
      drivers: `\n[dependencies]\nkernel = { path = "../kernel" }\n`,
      core: `\n[dependencies]\nkernel = { path = "../kernel" }\n`,
    });
    const src = path.join(tmp, "crates", "drivers", "src");
    await writeFile(path.join(src, "process.rs"), "pub(crate) fn spawn() {}\n");
    await writeFile(
      path.join(src, "fine.rs"),
      "use std::process::{\n    ExitStatus,\n    Stdio,\n};\nuse std::os::unix::process::CommandExt;\n",
    );
    assert.deepEqual((await checkCrateDependencies(tmp)).findings, [], "imports without Command pass");

    await writeFile(
      path.join(src, "ssh.rs"),
      [
        "use std::process::{",
        "    ExitStatus,",
        "    Command as Launcher,",
        "};",
        "fn k() {",
        '    let _c = Launcher::new("ssh");',
        "}",
      ].join("\n"),
    );
    await writeFile(
      path.join(tmp, "crates", "core", "src", "lib.rs"),
      "use tokio::{\n    process::{Child, Command},\n    sync::watch,\n};\n",
    );
    const blocked = await checkCrateDependencies(tmp);
    assert.deepEqual(
      blocked.findings.map((f) => `${f.file}:${f.line}`).sort(),
      ["crates/core/src/lib.rs:2", "crates/drivers/src/ssh.rs:3", "crates/drivers/src/ssh.rs:6"],
    );

    await rm(path.join(src, "ssh.rs"));
    await rm(path.join(tmp, "crates", "core", "src", "lib.rs"));
    await writeFile(path.join(tmp, "crates", "core", "src", "lib.rs"), "");
    await rm(path.join(src, "process.rs"));
    const missing = await checkCrateDependencies(tmp);
    assert.deepEqual(missing.findings.map((f) => `${f.file}:${f.line}`), ["crates/drivers/src/process.rs:1"]);
    assert.match(missing.findings[0].message, /process\.rs is missing/);
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath], { cwd: tmp }),
      (error) => error.code === 1 && /crates\/drivers\/src\/process\.rs:1 .*is missing/.test(error.stdout),
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
