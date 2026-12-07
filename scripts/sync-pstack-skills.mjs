#!/usr/bin/env node
/**
 * 职责：上游 `pstack` 技能包的确定性同步（`--sync`）与离线完整性校验（`--check` / `verifyPstackBundle`）。
 * 边界与依赖：仅依赖 Node 标准库与系统 `git`（仅 `--sync` 且未传 `--from` 时调用）；被 `scripts/check-pi-sidecar.mjs` 与 `scripts/package-client.mjs` 直接复用。
 * 核心不变量/约束：零符号链接；同步保留第一方 `adapter/noexp-adapter.md` 并剔除测试/语料目录；不篡改上游 `SKILL.md` 原文；`--check` 完全离线并执行与打包器一致的文件名与凭据安全扫描。
 */

import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { cp, lstat, mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs, promisify } from "node:util";

const execFileAsync = promisify(execFile);
const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const DEFAULT_REPO = "https://github.com/qiwihui/pstack-all.git";
const PSTACK_REL = "third_party/pstack";
const ADAPTER_REL = "adapter/noexp-adapter.md";
const ORCHESTRATOR_ID = "poteto-mode";

const PRUNED_NAMES = new Set(["test", "tests", "lean-corpus", "node_modules", ".DS_Store"]);
const VALID_CATEGORIES = new Set(["general", "research", "development", "operations", "analysis", "custom"]);
const CATEGORY_MAP = new Map([
  ["research", ["how", "why", "recall", "ketchup", "ketchup-video"]],
  ["analysis", ["benchmark-checklist", "blast-radius"]],
  ["operations", ["automate-me", "setup-pstack", "show-me-your-work"]],
  ["general", ["unslop", "no-prose", "in-your-own-words", "technical-writing", "teach", "reframe", "sharpen", "bro", "poteto-help"]],
].flatMap(([cat, ids]) => ids.map((id) => [id, cat])));

const SLUG_RE = /^[a-z0-9][a-z0-9-]{0,63}$/;
const SHA256_RE = /^[0-9a-f]{64}$/;
const COMMIT_RE = /^[0-9a-f]{40}$/;
const SEMVER_RE = /^\d+\.\d+\.\d+$/;
const GITHUB_REPO_RE = /^https:\/\/github\.com\/[^/]+\/[^/]+$/;
const BANNED_UI_RE = /\b(harness|hitl|offload(?:ed|ing|s)?|prism|rag)\b|live studio/i;
const FORBIDDEN_SEGMENT_RE = /^(?:\.env(?:\..*)?|\.noexp_secret(?:\..*)?|\.noexp_palace_.*\.secret(?:\..*)?|id_(?:rsa|dsa|ecdsa|ed25519)(?:\.pub)?|\.ssh)$/i;
const FORBIDDEN_SUFFIX_RE = /(?:\.log(?:\.\d+)?|\.pfx|\.p12|\.key|\.db(?:-wal|-shm)?)$/i;
const PRIVATE_KEY_RE = /-----BEGIN (?:RSA |EC |OPENSSH |DSA |ENCRYPTED )?PRIVATE KEY-----\s+[A-Za-z0-9+/=\r\n]{64,}/;
const CREDENTIAL_RE = /\b(?:sk-(?:proj-|ant-api\d+-)?[A-Za-z0-9_-]{24,}|gh[pousr]_[A-Za-z0-9]{30,}|AKIA[A-Z0-9]{16})\b/;
const UI_REPLACEMENTS = [
  [/\bharnesses\b/gi, "runtimes"], [/\bharness\b/gi, "runtime"], [/\bhitl\b/gi, "human review"],
  [/\boffloaded\b/gi, "delegated"], [/\boffloading\b/gi, "delegating"], [/\boffloads\b/gi, "delegates"],
  [/\boffload\b/gi, "delegate"], [/\bprism\b/gi, "workspace"], [/\brag\b/gi, "retrieval"], [/live studio/gi, "workspace"],
];

const compareAscii = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const sha256Buf = (buf) => createHash("sha256").update(buf).digest("hex");
const classifyKind = (slug) => (slug === ORCHESTRATOR_ID ? "orchestrator" : slug.startsWith("principle-") ? "principle" : "task");

export function isForbiddenReleaseName(rel) {
  return rel.split("/").some((s) => FORBIDDEN_SEGMENT_RE.test(s) || FORBIDDEN_SUFFIX_RE.test(s));
}

export function scanBufferSecrets(buf, knownSecrets = []) {
  const text = (typeof buf === "string" ? buf : buf.toString("latin1")).replaceAll("\0", "");
  if (PRIVATE_KEY_RE.test(text)) return "contains private key material";
  if (CREDENTIAL_RE.test(text) || knownSecrets.some((secret) => text.includes(secret))) {
    return "contains credential-like token";
  }
  return null;
}

function parseFrontmatter(markdown, label) {
  const match = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/.exec(markdown);
  if (!match) throw new Error(`${label}: missing YAML frontmatter`);
  const lines = match[1].split(/\r?\n/);
  const data = {};
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (!line.trim() || line.trim().startsWith("#")) continue;
    const keyMatch = /^([A-Za-z0-9_-]+):(?:\s*(.*))?$/.exec(line);
    if (!keyMatch) throw new Error(`${label}: unsupported frontmatter line: ${line}`);
    const [, key, rawVal = ""] = keyMatch;
    if (/^[>|][+-]?$/.test(rawVal)) {
      const folded = rawVal.startsWith(">");
      const block = [];
      while (i + 1 < lines.length && (/^\s+/.test(lines[i + 1]) || lines[i + 1] === "")) block.push(lines[++i]);
      const indents = block.filter((l) => l.trim().length > 0).map((l) => /^(\s*)/.exec(l)[1].length);
      const minIndent = indents.length > 0 ? Math.min(...indents) : 0;
      const stripped = block.map((l) => (l.length >= minIndent ? l.slice(minIndent) : ""));
      data[key] = (folded ? stripped.join("\n").replace(/([^\n])\n(?!\n)/g, "$1 ") : stripped.join("\n")).trim();
    } else if (rawVal.startsWith('"')) {
      data[key] = JSON.parse(rawVal);
    } else if (rawVal.startsWith("'")) {
      if (!rawVal.endsWith("'") || rawVal.length < 2) throw new Error(`${label}: unterminated single-quoted value`);
      data[key] = rawVal.slice(1, -1).replaceAll("''", "'");
    } else {
      data[key] = rawVal === "true" ? true : rawVal === "false" ? false : rawVal.trim();
    }
  }
  return data;
}

function sanitizeUiDescription(description) {
  let clean = description.replace(/\s+/g, " ").trim();
  for (const [re, next] of UI_REPLACEMENTS) clean = clean.replace(re, next);
  if (clean.length > 240) {
    let cut = clean.slice(0, 237);
    const lastSpace = cut.lastIndexOf(" ");
    if (lastSpace > 180) cut = cut.slice(0, lastSpace);
    clean = `${cut.replace(/[\s,;:.-]+$/, "")}...`;
  }
  return clean;
}

async function copyPrunedTree(srcDir, dstDir, relPrefix = "") {
  const srcStat = await lstat(srcDir);
  if (srcStat.isSymbolicLink() || !srcStat.isDirectory()) throw new Error(`expected real directory at ${relPrefix || srcDir}`);
  await mkdir(dstDir, { recursive: true });
  for (const name of (await readdir(srcDir)).sort(compareAscii)) {
    if (PRUNED_NAMES.has(name)) continue;
    const srcPath = path.join(srcDir, name);
    const dstPath = path.join(dstDir, name);
    const rel = relPrefix ? `${relPrefix}/${name}` : name;
    const st = await lstat(srcPath);
    if (st.isSymbolicLink()) throw new Error(`symlink rejected in upstream tree: ${rel}`);
    if (st.isDirectory()) await copyPrunedTree(srcPath, dstPath, rel);
    else if (st.isFile()) await cp(srcPath, dstPath);
    else throw new Error(`unsupported filesystem entry: ${rel}`);
  }
}

async function inspectTree(bundleDir) {
  const files = [];
  const findings = [];
  let totalBytes = 0;
  const walk = async (relDir = "") => {
    for (const name of (await readdir(path.join(bundleDir, relDir))).sort(compareAscii)) {
      const rel = relDir ? `${relDir}/${name}` : name;
      const st = await lstat(path.join(bundleDir, rel));
      if (PRUNED_NAMES.has(name)) { findings.push({ file: `${PSTACK_REL}/${rel}`, message: `pruned path must not exist in bundle: ${rel}` }); continue; }
      if (st.isSymbolicLink()) { findings.push({ file: `${PSTACK_REL}/${rel}`, message: "symlinks are forbidden in third_party/pstack" }); continue; }
      if (st.isDirectory()) await walk(rel);
      else if (st.isFile()) { totalBytes += st.size; files.push(rel); }
      else findings.push({ file: `${PSTACK_REL}/${rel}`, message: "unsupported non-regular entry" });
    }
  };
  await walk();
  const hashes = new Map();
  const hash = createHash("sha256");
  for (const rel of files.sort(compareAscii)) {
    if (isForbiddenReleaseName(rel)) findings.push({ file: `${PSTACK_REL}/${rel}`, message: "forbidden release filename" });
    const buf = await readFile(path.join(bundleDir, rel));
    const secretHit = scanBufferSecrets(buf);
    if (secretHit) findings.push({ file: `${PSTACK_REL}/${rel}`, message: secretHit });
    const digest = sha256Buf(buf);
    hashes.set(rel, digest);
    if (rel !== "manifest.json") hash.update(`${rel}\0${digest}\n`);
  }
  return { files, hashes, treeSha256: hash.digest("hex"), findings, totalBytes };
}

async function listSkillSlugs(bundleDir) {
  const entries = await readdir(path.join(bundleDir, "skills"), { withFileTypes: true });
  return entries.filter((e) => e.isDirectory()).map((e) => e.name).sort(compareAscii);
}

async function buildManifest(bundleDir, upstream) {
  const tree = await inspectTree(bundleDir);
  if (tree.findings.length > 0) throw new Error(tree.findings.map((f) => `${f.file}: ${f.message}`).join("\n"));
  const skills = [];
  for (const slug of await listSkillSlugs(bundleDir)) {
    const skillRel = `skills/${slug}/SKILL.md`;
    const fm = parseFrontmatter(await readFile(path.join(bundleDir, skillRel), "utf8"), skillRel);
    const description = typeof fm.description === "string" ? fm.description.trim() : "";
    const prefix = `skills/${slug}/`;
    skills.push({
      id: slug,
      name: typeof fm.name === "string" && fm.name.trim() ? fm.name.trim() : slug,
      kind: classifyKind(slug),
      category: CATEGORY_MAP.get(slug) ?? "development",
      description,
      uiDescription: sanitizeUiDescription(description),
      disableModelInvocation: fm["disable-model-invocation"] === true,
      relativePath: skillRel,
      referenceFiles: tree.files.filter((rel) => rel.startsWith(prefix) && rel !== skillRel),
      sha256: tree.hashes.get(skillRel),
    });
  }
  return {
    schemaVersion: 1,
    packId: "pstack",
    version: String(upstream.version ?? ""),
    license: "MIT",
    upstreamRepo: String(upstream.repo ?? ""),
    upstreamCommit: String(upstream.commit ?? ""),
    adapterRelativePath: ADAPTER_REL,
    orchestratorSkillId: ORCHESTRATOR_ID,
    treeSha256: tree.treeSha256,
    skills,
  };
}

async function verifyBundleDir(bundleDir) {
  const findings = [];
  const add = (rel, message) => findings.push({ file: `${PSTACK_REL}/${rel}`, message });
  for (const reqFile of ["LICENSE", "manifest.json", ADAPTER_REL]) {
    try {
      if (!(await lstat(path.join(bundleDir, reqFile))).isFile()) add(reqFile, "must be a regular file");
    } catch (error) {
      add(reqFile, error?.code === "ENOENT" ? "missing required bundle file" : `cannot stat: ${error.message}`);
    }
  }
  if (findings.length > 0) return { ok: false, findings, manifest: null, skillCount: 0, fileCount: 0, totalBytes: 0 };

  if (!(await readFile(path.join(bundleDir, "LICENSE"), "utf8")).includes("MIT License")) add("LICENSE", "must contain MIT License text");
  const tree = await inspectTree(bundleDir);
  findings.push(...tree.findings);

  let manifest;
  try {
    manifest = JSON.parse(await readFile(path.join(bundleDir, "manifest.json"), "utf8"));
  } catch (error) {
    add("manifest.json", `invalid JSON: ${error.message}`);
    return { ok: false, findings, manifest: null, skillCount: 0, fileCount: tree.files.length, totalBytes: tree.totalBytes };
  }

  const headerChecks = [
    [manifest.schemaVersion === 1, "schemaVersion must be 1"],
    [manifest.packId === "pstack", 'packId must be "pstack"'],
    [SEMVER_RE.test(String(manifest.version)), "version must be x.y.z"],
    [manifest.license === "MIT", 'license must be "MIT"'],
    [GITHUB_REPO_RE.test(String(manifest.upstreamRepo)), "upstreamRepo must be an https GitHub repo"],
    [COMMIT_RE.test(String(manifest.upstreamCommit)), "upstreamCommit must be a 40-char lowercase hex SHA"],
    [manifest.adapterRelativePath === ADAPTER_REL, `adapterRelativePath must be "${ADAPTER_REL}"`],
    [manifest.orchestratorSkillId === ORCHESTRATOR_ID, `orchestratorSkillId must be "${ORCHESTRATOR_ID}"`],
    [SHA256_RE.test(String(manifest.treeSha256)) && manifest.treeSha256 === tree.treeSha256, `treeSha256 mismatch (expected ${tree.treeSha256})`],
  ];
  for (const [ok, msg] of headerChecks) if (!ok) add("manifest.json", msg);

  const skills = Array.isArray(manifest.skills) ? manifest.skills : [];
  if (skills.length === 0) add("manifest.json", "skills array must be non-empty");
  let diskSlugs = [];
  try {
    diskSlugs = await listSkillSlugs(bundleDir);
  } catch (error) {
    add("skills", error?.code === "ENOENT" ? "missing skills directory" : `cannot read skills: ${error.message}`);
  }
  const manifestSlugs = skills.map((s) => s?.id).filter((id) => typeof id === "string");
  if (JSON.stringify([...manifestSlugs].sort(compareAscii)) !== JSON.stringify(manifestSlugs)) add("manifest.json", "skills must be sorted in deterministic ASCII order by id");
  if (JSON.stringify(diskSlugs) !== JSON.stringify([...new Set(manifestSlugs)].sort(compareAscii))) add("manifest.json", "manifest skills list does not match skills/ directories on disk");
  if (!manifestSlugs.includes(ORCHESTRATOR_ID)) add("manifest.json", `skills must include orchestrator "${ORCHESTRATOR_ID}"`);

  for (const skill of skills) {
    const id = String(skill?.id ?? "");
    const skillRel = `skills/${id}/SKILL.md`;
    if (!SLUG_RE.test(id) || id.includes("--")) add(skillRel, `invalid skill slug "${id}"`);
    if (skill.kind !== classifyKind(id)) add(skillRel, `unexpected kind "${skill.kind}"`);
    if (!VALID_CATEGORIES.has(skill.category)) add(skillRel, `invalid category "${skill.category}"`);
    if (typeof skill.description !== "string" || skill.description.length === 0 || skill.description.length > 1024) add(skillRel, "description must be 1..1024 chars");
    if (typeof skill.uiDescription !== "string" || skill.uiDescription.length === 0 || skill.uiDescription.length > 240 || /[\r\n]/.test(skill.uiDescription)) {
      add(skillRel, "uiDescription must be single-line and 1..240 chars");
    } else if (BANNED_UI_RE.test(skill.uiDescription)) {
      add(skillRel, `uiDescription contains forbidden UI term: "${skill.uiDescription}"`);
    }
    if (typeof skill.disableModelInvocation !== "boolean") add(skillRel, "disableModelInvocation must be boolean");
    if (skill.relativePath !== skillRel) add(skillRel, `relativePath must be "${skillRel}"`);
    const actualSha = tree.hashes.get(skillRel);
    if (!actualSha || skill.sha256 !== actualSha) add(skillRel, "SKILL.md sha256 mismatch");
    const expectedRefs = tree.files.filter((rel) => rel.startsWith(`skills/${id}/`) && rel !== skillRel);
    if (JSON.stringify(skill.referenceFiles) !== JSON.stringify(expectedRefs)) add(skillRel, "referenceFiles mismatch against files on disk");
  }

  return { ok: findings.length === 0, findings, manifest, skillCount: skills.length, fileCount: tree.files.length, totalBytes: tree.totalBytes };
}

export async function verifyPstackTree(bundleDir) {
  return verifyBundleDir(bundleDir);
}

export async function verifyPstackBundle(rootDir = DEFAULT_ROOT, bundleDirOverride) {
  return verifyBundleDir(bundleDirOverride ?? path.join(rootDir, PSTACK_REL));
}

async function syncPstack({ rootDir = DEFAULT_ROOT, repo = DEFAULT_REPO, ref = "main", from }) {
  const bundleDir = path.join(rootDir, PSTACK_REL);
  const adapterAbs = path.join(bundleDir, ADAPTER_REL);
  const adapterStat = await lstat(adapterAbs).catch((e) => { throw new Error(`first-party adapter missing (${PSTACK_REL}/${ADAPTER_REL}): ${e.message}`); });
  if (!adapterStat.isFile()) throw new Error(`first-party adapter must be a regular file: ${PSTACK_REL}/${ADAPTER_REL}`);

  const work = await mkdtemp(path.join(tmpdir(), "noexp-pstack-sync-"));
  try {
    const sourceDir = from ? path.resolve(from) : path.join(work, "upstream");
    if (!from) {
      await execFileAsync("git", ["clone", "--quiet", "--depth", "1", "--branch", ref, repo, sourceDir], { maxBuffer: 16 * 1024 * 1024, timeout: 120_000 });
    }
    const upstream = JSON.parse(await readFile(path.join(sourceDir, ".pstack-upstream.json"), "utf8"));
    const licenseSrc = path.join(sourceDir, "pstack/LICENSE");
    if (!(await lstat(licenseSrc)).isFile()) throw new Error("pstack/LICENSE must be a regular file");

    const stage = path.join(work, "stage");
    await mkdir(path.join(stage, "adapter"), { recursive: true });
    await cp(licenseSrc, path.join(stage, "LICENSE"));
    await cp(adapterAbs, path.join(stage, ADAPTER_REL));
    await copyPrunedTree(path.join(sourceDir, "pstack/agents"), path.join(stage, "agents"), "agents");
    await copyPrunedTree(path.join(sourceDir, "pstack/skills"), path.join(stage, "skills"), "skills");

    const manifest = await buildManifest(stage, upstream);
    await writeFile(path.join(stage, "manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
    const check = await verifyBundleDir(stage);
    if (!check.ok) throw new Error(`staged bundle failed verification:\n${check.findings.map((f) => `- ${f.file}: ${f.message}`).join("\n")}`);

    await mkdir(bundleDir, { recursive: true });
    for (const rel of ["LICENSE", "agents", "skills", "manifest.json"]) {
      await rm(path.join(bundleDir, rel), { recursive: true, force: true });
      await cp(path.join(stage, rel), path.join(bundleDir, rel), { recursive: true });
    }
    return check;
  } finally {
    await rm(work, { recursive: true, force: true });
  }
}

async function main(argv = process.argv.slice(2)) {
  const { values } = parseArgs({
    args: argv,
    options: {
      sync: { type: "boolean", default: false }, check: { type: "boolean", default: false },
      repo: { type: "string", default: DEFAULT_REPO }, ref: { type: "string", default: "main" },
      from: { type: "string" }, help: { type: "boolean", short: "h", default: false },
    },
  });
  if (values.help) { process.stdout.write("Usage: node scripts/sync-pstack-skills.mjs --sync [--repo URL] [--ref REF] [--from DIR] | --check\n"); return 0; }
  if (values.sync === values.check) throw new Error("pass exactly one of --sync or --check");
  if (values.sync) {
    const res = await syncPstack({ repo: values.repo, ref: values.ref, from: values.from });
    process.stdout.write(`pstack ${res.manifest.version} synced: ${res.skillCount} skills, ${res.fileCount} files (${res.totalBytes} bytes), treeSha256=${res.manifest.treeSha256}\n`);
    return 0;
  }
  const res = await verifyPstackBundle(DEFAULT_ROOT);
  if (!res.ok) { for (const f of res.findings) process.stderr.write(`${f.file}: ${f.message}\n`); return 1; }
  process.stdout.write(`pstack ${res.manifest.version} verified: ${res.skillCount} skills, ${res.fileCount} files (${res.totalBytes} bytes)\n`);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().then(
    (code) => { process.exitCode = code; },
    (error) => { process.stderr.write(`sync-pstack-skills: ${error.message}\n`); process.exitCode = 1; },
  );
}
