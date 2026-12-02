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

test("[INFRA-01] check rule 18 scans every .rs file under crates/kernel/src, subdirectories included", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-port-defaults-split-"));
  try {
    const src = path.join(tmp, "crates", "kernel", "src");
    await mkdir(path.join(src, "ports"), { recursive: true });
    await writeFile(path.join(src, "lib.rs"), "pub mod ports;\npub mod computer;\n");
    await writeFile(
      path.join(src, "ports", "browser.rs"),
      [
        `pub trait BrowserDriver: Send + Sync {`,
        `    async fn allocate_page(&self, _space_id: &str) -> AppResult<String> {`,
        `        Ok("p1".to_string())`,
        `    }`,
        `}`,
      ].join("\n"),
    );
    await writeFile(
      path.join(src, "computer.rs"),
      [
        `pub trait ComputerDriver: Send + Sync {`,
        `    async fn status(&self) -> AppResult<ComputerStatus>;`,
        `    async fn cancel_active(&self) -> AppResult<bool> {`,
        `        Ok(false)`,
        `    }`,
        `}`,
      ].join("\n"),
    );
    const result = await checkPortDefaults(tmp);
    assert.deepEqual(
      result.findings.map((f) => `${f.file}:${f.line} ${f.message.split(" never")[0]}`),
      [
        "crates/kernel/src/computer.rs:3 default body of ComputerDriver::cancel_active",
        "crates/kernel/src/ports/browser.rs:2 default body of BrowserDriver::allocate_page",
      ],
      "a port trait outside ports.rs, or split into a subdirectory, is still checked",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[INFRA-01] check rule 18 fails loudly when no port trait is found under crates/kernel/src", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-port-defaults-empty-"));
  try {
    const missing = await checkPortDefaults(tmp);
    assert.deepEqual(
      missing.findings.map((f) => `${f.rule} ${f.file}`),
      ["port-defaults crates/kernel/src"],
      "a missing kernel source directory must not pass with nothing checked",
    );
    assert.match(missing.findings[0].message, /no trait found/);

    await mkdir(path.join(tmp, "crates", "kernel", "src"), { recursive: true });
    await writeFile(path.join(tmp, "crates", "kernel", "src", "lib.rs"), "// trait Foo { fn f(&self) {} }\npub fn f() {}\n");
    const traitless = await checkPortDefaults(tmp);
    assert.deepEqual(
      traitless.findings.map((f) => `${f.rule} ${f.file}`),
      ["port-defaults crates/kernel/src"],
      "kernel files without any trait (a trait only inside a comment does not count) must fail the rule",
    );
    await assert.rejects(
      execFileAsync(process.execPath, [scriptPath, "--json"], { cwd: tmp }),
      (err) => err.code === 1 && JSON.parse(err.stdout).checks["port-defaults"].findings.length === 1,
      "finding no port trait must fail pnpm check",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[INFRA-01] check rule 18 flags a default body that mentions self but still returns a literal", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-port-defaults-literal-"));
  try {
    await mkdir(path.join(tmp, "crates", "kernel", "src"), { recursive: true });
    await writeFile(
      path.join(tmp, "crates", "kernel", "src", "ports.rs"),
      [
        `pub trait BrowserDriver: Send + Sync {`,
        `    async fn status(&self) -> AppResult<Status>;`,
        `    async fn allocate_page(&self, _space_id: &str) -> AppResult<String> {`,
        `        let _ = self;`,
        `        Ok("p1".into())`,
        `    }`,
        `    async fn page_count(&self) -> Option<u32> {`,
        `        let _ = &self;`,
        `        Some(3)`,
        `    }`,
        `    async fn profiles(&self) -> AppResult<Vec<String>> {`,
        `        let _unused = self.status().await;`,
        `        Ok(vec![])`,
        `    }`,
        `    fn pages(&self) -> Vec<String> {`,
        `        drop(self);`,
        `        Vec::new()`,
        `    }`,
        `    fn label(&self) -> String {`,
        `        let _ = self;`,
        `        String::new()`,
        `    }`,
        `    fn retries(&self) -> u32 {`,
        `        let _ = self;`,
        `        0`,
        `    }`,
        `    fn ready(&self) -> bool {`,
        `        let _ = self;`,
        `        true`,
        `    }`,
        `    fn busy(&self) -> bool {`,
        `        let _ = self;`,
        `        return false;`,
        `    }`,
        `    async fn health(&self) -> AppResult<String> {`,
        `        let _ = self;`,
        `        Ok(String::from("ready"))`,
        `    }`,
        `    async fn finish_space(&self, space_id: &str) -> AppResult<bool> {`,
        `        self.release_space(space_id).await`,
        `    }`,
        `    async fn health_check(&self) -> AppResult<String> {`,
        `        let st = self.status().await?;`,
        `        Ok(if st.available { format!("ready {}", st.version) } else { format!("unavailable: {}", st.detail) })`,
        `    }`,
        `    async fn is_ready(&self) -> AppResult<bool> {`,
        `        let st = self.status().await?;`,
        `        Ok(st.available)`,
        `    }`,
        `}`,
      ].join("\n"),
    );
    const result = await checkPortDefaults(tmp);
    assert.deepEqual(
      result.findings.map((f) => `${f.line} ${f.message.split(" ")[3]}`),
      [
        "3 BrowserDriver::allocate_page",
        "7 BrowserDriver::page_count",
        "11 BrowserDriver::profiles",
        "15 BrowserDriver::pages",
        "19 BrowserDriver::label",
        "23 BrowserDriver::retries",
        "27 BrowserDriver::ready",
        "31 BrowserDriver::busy",
        "35 BrowserDriver::health",
      ],
      "a literal or literal-wrapped return value is flagged even when the body mentions self; results derived from self are not",
    );
    assert.match(result.findings[0].message, /returns a fixed value/);
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});

test("[INFRA-01] check rule 18 flags a literal in any return position: nested return, if/else and match tails, format! and parenthesised literals", async () => {
  const tmp = await mkdtemp(path.join(os.tmpdir(), "noexp-check-port-defaults-branches-"));
  try {
    await mkdir(path.join(tmp, "crates", "kernel", "src"), { recursive: true });
    await writeFile(
      path.join(tmp, "crates", "kernel", "src", "ports.rs"),
      [
        `pub trait BrowserDriver: Send + Sync {`,
        `    async fn status(&self) -> AppResult<Status>;`,
        `    async fn allocate_page(&self, space_id: &str) -> AppResult<String> {`,
        `        if self.status().await?.available {`,
        `            return Ok("p1".into());`,
        `        }`,
        `        self.open_page(space_id).await`,
        `    }`,
        `    async fn page_label(&self, space_id: &str) -> AppResult<String> {`,
        `        let st = self.status().await?;`,
        `        if st.available {`,
        `            self.open_page(space_id).await`,
        `        } else {`,
        `            Ok("p1".to_string())`,
        `        }`,
        `    }`,
        `    async fn page_kind(&self) -> AppResult<String> {`,
        `        match self.status().await? {`,
        `            Status { available: true, .. } => self.kind().await,`,
        `            _ => Ok(String::from("p1")),`,
        `        }`,
        `    }`,
        `    async fn page_name(&self) -> AppResult<String> {`,
        `        let _ = self;`,
        `        Ok(format!("p1"))`,
        `    }`,
        `    async fn page_title(&self) -> AppResult<String> {`,
        `        let _ = self;`,
        `        Ok(("p1").into())`,
        `    }`,
        `    async fn page_ready(&self) -> AppResult<bool> {`,
        `        let st = self.status().await?;`,
        `        Ok(match st.available { true => self.probe().await?, false => { false } })`,
        `    }`,
        `    async fn version(&self) -> AppResult<String> {`,
        `        let st = self.status().await?;`,
        `        let v = st.version;`,
        `        Ok(format!("ready {v}"))`,
        `    }`,
        `    async fn health(&self) -> AppResult<String> {`,
        `        let st = self.status().await?;`,
        `        if !st.available {`,
        `            return Err(AppError::Browser(format!("unavailable: {}", st.detail)));`,
        `        }`,
        `        match st.mode {`,
        `            Mode::Fast => Ok(format!("fast {}", st.version)),`,
        `            other => Ok(format!("{other:?}")),`,
        `        }`,
        `    }`,
        `}`,
      ].join("\n"),
    );
    const result = await checkPortDefaults(tmp);
    assert.deepEqual(
      result.findings.map((f) => `${f.line} ${f.message.split(" ")[3]}`),
      [
        "3 BrowserDriver::allocate_page",
        "9 BrowserDriver::page_label",
        "17 BrowserDriver::page_kind",
        "23 BrowserDriver::page_name",
        "27 BrowserDriver::page_title",
        "31 BrowserDriver::page_ready",
      ],
      "a literal returned from a nested return, an if/else or match tail, format!(\"literal\") or (\"literal\").into() is flagged; results derived from self in every return position are not",
    );
  } finally {
    await rm(tmp, { recursive: true, force: true });
  }
});
