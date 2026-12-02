import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { checkPortDefaults } from "../scripts/check-port-defaults.mjs";

const execFileAsync = promisify(execFile);
const scriptPath = path.resolve("scripts/check.mjs");

test("[INFRA-01] the kernel ports carry no default body that fabricates a result", async () => {
  const result = await checkPortDefaults(path.resolve("."));
  assert.equal(result.status, "active");
  assert.equal(result.severity, "error");
  assert.deepEqual(
    result.findings.map((f) => `${f.file}:${f.line} ${f.message.split(" never")[0]}`),
    [],
    "every port method either is required or derives its default from other methods through self",
  );
});

test("[INFRA-01] check rule 18 rejects a port default body that returns a fixed value and fails pnpm check", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-port-defaults-"));
  try {
    await mkdir(path.join(tmp, "crates", "kernel", "src"), { recursive: true });
    await writeFile(
      path.join(tmp, "crates", "kernel", "src", "ports.rs"),
      [
        `#[async_trait]`,
        `pub trait BrowserDriver: Send + Sync {`,
        `    async fn release_space(&self, space_id: &str) -> AppResult<bool>;`,
        `    async fn allocate_page(&self, _space_id: &str) -> AppResult<String> {`,
        `        Ok("p1".to_string())`,
        `    }`,
        `    async fn is_available(&self) -> bool {`,
        `        true`,
        `    }`,
        `    async fn list_profiles(&self) -> AppResult<Vec<BrowserProfileInfo>> {`,
        `        Ok(Vec::new())`,
        `    }`,
        `    async fn pick_element(&self, _space_id: &str) -> AppResult<Value> {`,
        `        // a comment naming self does not make it derived`,
        `        Err(AppError::Browser("self { unavailable".to_string()))`,
        `    }`,
        `    async fn finish_space(&self, space_id: &str) -> AppResult<bool> {`,
        `        self.release_space(space_id).await`,
        `    }`,
        `}`,
        `pub trait SshDriver: Send + Sync {`,
        `    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {`,
        `        Ok(vec![])`,
        `    }`,
        `    fn run(&self, f: &dyn Fn() -> Vec<u8>) -> AppResult<()>;`,
        `}`,
      ].join("\n"),
    );
    const result = await checkPortDefaults(tmp);
    assert.deepEqual(
      result.findings.map((f) => `${f.rule} ${f.file}:${f.line}`),
      [
        "port-defaults crates/kernel/src/ports.rs:4",
        "port-defaults crates/kernel/src/ports.rs:7",
        "port-defaults crates/kernel/src/ports.rs:10",
        "port-defaults crates/kernel/src/ports.rs:13",
        "port-defaults crates/kernel/src/ports.rs:22",
      ],
      "fixed Ok values, literals, empty Vecs and fixed errors are flagged; the self-derived finish_space and required methods are not",
    );
    assert.match(result.findings[0].message, /BrowserDriver::allocate_page/);
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath, "--json"], { cwd: tmp }),
      (err) => err.code === 1 && JSON.parse(err.stdout).checks["port-defaults"].findings.length === 5,
      "a fabricating port default must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
