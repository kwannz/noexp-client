import test from "node:test";
import { execFile } from "node:child_process";
import { once } from "node:events";
import net from "node:net";
import { promisify } from "node:util";
import { DatabaseSync } from "node:sqlite";
import assert from "node:assert/strict";
import { chmod, mkdir, mkdtemp, readFile, readdir, realpath, rename, rm, stat, symlink, unlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { ShellClient } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

const east = "Pacific/Kiritimati";
const west = "Pacific/Honolulu";

function localDate(timeZone, time) {
  const zone = process.platform === "win32" ? undefined : timeZone;
  return new Intl.DateTimeFormat("sv-SE", { timeZone: zone, year: "numeric", month: "2-digit", day: "2-digit" }).format(time);
}

async function freshProfile(t) {
  const root = await realpath(await mkdtemp(path.join(tmpdir(), "noexp-managed-workspace-")));
  let server;
  let client;
  deferCleanup(t, async () => {
    client?.close();
    if (server) await server.stop();
    await rm(root, { recursive: true, force: true });
  });
  const documents = path.join(root, "Documents");
  const dist = path.join(root, "dist");
  await Promise.all([mkdir(documents), mkdir(dist)]);
  await writeFile(path.join(dist, "index.html"), "<!doctype html><title>Workspace</title>");
  const binary = serverBinary().path;
  async function reopen(timeZone = east) {
    client?.close();
    if (server) await server.stop();
    server = await startServer({
      binary, dataDir: path.join(root, "profile"), distDir: dist,
      extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents, TZ: timeZone },
    });
    client = new ShellClient(server.port);
    const session = await client.openSession();
    assert.equal(session.status, 200);
    await client.openEvents();
    return client;
  }
  const initial = await reopen();
  return { documents, root, client: initial, dbPath: server.dbPath, reopen, killServer: () => process.kill(server.pid, "SIGKILL") };
}

function newChat(client, title) {
  return client.command("create_conversation", { title, activeModel: null, skillId: null });
}

test("concurrent creation binds one dated folder and publishes one location, including after renaming and reopening another local day", async (t) => {
  const { documents, client, reopen } = await freshProfile(t);
  const { id } = await newChat(client, "Original chat");
  const args = { conversationId: id };
  const before = Date.now();
  const statuses = await Promise.all(Array.from({ length: 8 }, () =>
    client.command("create_workspace", { ...args, name: "审计项目" }),
  ));
  const after = Date.now();
  const [first] = statuses;
  assert.ok(statuses.every((s) => s.rootPath === first.rootPath && s.isGitRepo === false && s.worktreePath == null));
  const folder = first.rootPath;
  const [base, day, project] = path.relative(documents, folder).split(path.sep);
  assert.equal(base, "noexp");
  assert.ok([localDate(east, before), localDate(east, after)].includes(day), day);
  assert.match(project, /^审计项目-[0-9a-f]{6,12}$/i);
  assert.deepEqual(await readdir(path.join(documents, base, day)), [project]);
  assert.deepEqual(await readdir(folder), []);
  const created = (event) => event.event === "conversation:workspace_created" && event.payload.conversationId === id;
  assert.deepEqual((await client.waitFor(created, 2000))?.payload, { conversationId: id, workspaceRoot: folder });
  assert.equal(client.events.filter(created).length, 1);
  await client.command("rename_conversation", { ...args, title: "Renamed conversation" });
  const resumed = await reopen(west);
  assert.equal((await resumed.command("create_workspace", { ...args, name: "New name" })).rootPath, folder);
  assert.equal((await resumed.command("get_conversation_tree", args)).conversation.workspaceRoot, folder);
  assert.deepEqual(await readdir(path.join(documents, base)), [day]);
  const listing = await resumed.command("browse_local_directories", { path: documents });
  assert.deepEqual(listing.recentFolders, [folder]);
});

test("an explicit open can share its existing folder, and a missing completed binding never provisions a replacement", async (t) => {
  const { root, documents, client } = await freshProfile(t);
  const existing = path.join(root, "existing");
  await mkdir(existing);
  await writeFile(path.join(existing, "input.txt"), "existing data");
  const a = await newChat(client, "First");
  const b = await newChat(client, "Second");
  for (const { id } of [a, b]) {
    const args = { conversationId: id };
    await client.command("bind_workspace", { ...args, workspaceRoot: existing });
    assert.equal((await client.command("create_workspace", { ...args, name: "Should reuse" })).rootPath, existing);
    assert.equal((await client.command("read_workspace_file", { ...args, relPath: "input.txt" })).content, "existing data");
  }
  assert.deepEqual(await readdir(existing), ["input.txt"]);
  await rename(existing, path.join(root, "moved"));
  for (const { id } of [a, b]) {
    const args = { conversationId: id };
    for (const cmd of ["create_workspace", "list_workspace_entries", "get_workspace_status"]) {
      const response = await client.commandRaw(cmd, args);
      assert.ok(response.status >= 400, cmd);
      assert.equal(response.json?.code, "WKS-033", cmd);
    }
    assert.equal((await client.command("get_conversation_tree", args)).conversation.workspaceRoot, existing);
  }
  assert.deepEqual(await readdir(documents), []);
  assert.equal(await readFile(path.join(root, "moved", "input.txt"), "utf8"), "existing data");
});

test("status reads and denied Plan edits leave chats unbound until a local file operation needs a directory", async (t) => {
  const { documents, client } = await freshProfile(t);
  const { id } = await newChat(client, "Files");
  const args = { conversationId: id };
  assert.equal((await client.command("get_workspace_status", args)).rootPath, "");
  assert.equal((await client.command("get_conversation_tree", args)).conversation.workspaceRoot ?? null, null);
  await client.command("set_conversation_permission", { ...args, mode: "plan" });
  const denied = await client.commandRaw("write_workspace_file", { ...args, relPath: "blocked.txt", content: "blocked" });
  assert.equal(denied.json?.code, "PRM-010");
  assert.deepEqual(await readdir(documents), []);
  await client.command("set_conversation_permission", { ...args, mode: "collaborate" });
  await client.command("write_workspace_file", { ...args, relPath: "hello.txt", content: "first file", expectedRevision: null });
  const status = await client.command("get_workspace_status", args);
  assert.equal(await readFile(path.join(status.rootPath, "hello.txt"), "utf8"), "first file");
  assert.equal(status.isGitRepo, false);
  const second = await newChat(client, "Read");
  assert.deepEqual(await client.command("list_workspace_entries", { conversationId: second.id }), []);
  assert.notEqual((await client.command("get_workspace_status", { conversationId: second.id })).rootPath, status.rootPath);
});

test("a provisioning failure survives process restart and resumes the same reservation after midnight", async (t) => {
  const { documents, client, reopen, dbPath } = await freshProfile(t);
  const { id } = await newChat(client, "Chat");
  const args = { conversationId: id };
  const blocked = path.join(documents, "noexp");
  await writeFile(blocked, "a regular file blocks directory creation");
  const before = Date.now();
  const failed = await client.commandRaw("create_workspace", { ...args, name: "Reserved" });
  const after = Date.now();
  assert.ok(failed.status >= 400);
  assert.equal(await readFile(blocked, "utf8"), "a regular file blocks directory creation");
  const db = new DatabaseSync(dbPath);
  let prior;
  try {
    const row = db.prepare("SELECT workspace_root AS path, workspace_creation_pending AS pending FROM conversations WHERE id = ?").get(id);
    assert.equal(row.pending, 1);
    const date = path.basename(path.dirname(row.path));
    assert.ok([localDate(east, before), localDate(east, after)].includes(date), date);
    // Persist the same pending name under a previous date to exercise rollover even on Windows,
    // whose native local-time API uses the configured OS zone independently of POSIX TZ.
    prior = path.join(blocked, "2020-04-03", path.basename(row.path));
    db.prepare("UPDATE conversations SET workspace_root = ? WHERE id = ?").run(prior, id);
  } finally {
    db.close();
  }
  const resumed = await reopen(west);
  await rm(blocked);
  await resumed.command("rename_conversation", { ...args, title: "Renamed after failure" });
  const { rootPath } = await resumed.command("create_workspace", { ...args, name: "Changed" });
  const leaf = path.basename(rootPath);
  const day = path.basename(path.dirname(rootPath));
  assert.match(leaf, /^Reserved-[0-9a-f]{6,12}$/i);
  assert.equal(rootPath, prior);
  assert.deepEqual(await readdir(blocked), [day]);
  assert.deepEqual(await readdir(path.join(blocked, day)), [leaf]);
});

test("the real terminal denies Plan writes and a declined Collaborate command without creating a workspace", async (t) => {
  const { documents, client } = await freshProfile(t);
  const { id } = await newChat(client, "Terminal");
  const args = { conversationId: id };
  const request = { req: { ...args, command: "mkdir unapproved" } };
  await client.command("set_conversation_permission", { ...args, mode: "plan" });
  const plan = await client.commandRaw("execute_terminal_command", request);
  assert.equal(plan.json?.code, "PRM-012");
  assert.deepEqual(await readdir(documents), []);
  await client.command("set_conversation_permission", { ...args, mode: "collaborate" });
  const running = client.commandRaw("execute_terminal_command", request);
  const ask = await client.waitFor((e) => e.event === "ask:required" && e.payload.conversationId === id, 3000);
  assert.ok(ask, "the terminal command must request approval");
  await client.command("resolve_ask", { requestId: ask.payload.requestId, approved: false,
    decision: { decision: "deny", note: "Declined by terminal test" } });
  assert.ok((await running).status >= 400);
  assert.deepEqual(await readdir(documents), []);
  assert.equal((await client.command("get_conversation_tree", args)).conversation.workspaceRoot ?? null, null);
});

for (const occupied of [[], ["preexisting.txt"]]) {
  const kind = occupied.length === 0 ? "an empty directory" : "a nonempty directory";
  test(`a resumed reservation refuses ${kind} created by another process`, async (t) => {
    const { documents, client, reopen, dbPath } = await freshProfile(t);
    const { id } = await newChat(client, "Occupied");
    const args = { conversationId: id };
    const base = path.join(documents, "noexp");
    await writeFile(base, "blocked");
    const error = await client.commandRaw("create_workspace", args);
    assert.ok(error.status >= 400);
    const db = new DatabaseSync(dbPath);
    let reserved;
    try {
      reserved = db.prepare("SELECT workspace_root FROM conversations WHERE id = ? AND workspace_creation_pending = 1").get(id).workspace_root;
    } finally {
      db.close();
    }
    assert.ok(reserved.startsWith(base + path.sep));
    await rm(base);
    await mkdir(reserved, { recursive: true });
    const marker = path.join(reserved, "preexisting.txt");
    if (occupied.length) await writeFile(marker, "belongs to a different folder");
    const resumed = await reopen();
    const collision = await resumed.commandRaw("create_workspace", args);
    assert.ok(collision.status >= 400, `expected occupied directory error, got HTTP ${collision.status}`);
    assert.equal(collision.json?.code, "WKS-035");
    assert.deepEqual(await readdir(reserved), occupied);
    if (occupied.length) assert.equal(await readFile(marker, "utf8"), "belongs to a different folder");
    assert.equal((await resumed.command("get_conversation_tree", args)).conversation.workspaceRoot ?? null, null);
  });
}

const afterWorkspacePublish = "BEFORE UPDATE OF workspace_creation_pending ON conversations WHEN OLD.workspace_creation_pending = 1 AND NEW.workspace_creation_pending = 0";
const workspaceFaults = [
  {
    name: "after directory publication and before its SQLite commit",
    trigger: afterWorkspacePublish,
    pending: 1, hasReceipt: true,
  },
  {
    name: "after publication commits and before removing the receipt",
    trigger: "BEFORE UPDATE OF workspace_creation_token ON conversations WHEN OLD.workspace_creation_pending = 0 AND OLD.workspace_creation_token IS NOT NULL AND NEW.workspace_creation_token IS NULL",
    pending: 0, hasReceipt: true,
  },
  {
    name: "after removing the receipt and before recording the completed binding",
    trigger: "BEFORE INSERT ON recent_workspaces",
    pending: 0, hasReceipt: false,
  },
];

for (const fault of workspaceFaults) {
  test(`restart recovers the shared directory ${fault.name}`, async (t) => {
    const { documents, client, reopen, dbPath, killServer } = await freshProfile(t);
    const parent = await newChat(client, "Faulted creation");
    const child = await client.command("fork_conversation", { conversationId: parent.id });
    const db = new DatabaseSync(dbPath);
    deferCleanup(t, () => db.close());
    db.exec(`CREATE TRIGGER interrupt_creation ${fault.trigger} BEGIN SELECT RAISE(ABORT, 'injected workspace transaction failure'); END;`);
    const failed = await client.commandRaw("create_workspace", { conversationId: parent.id });
    assert.ok(failed.status >= 400);
    assert.match(failed.text, /injected workspace transaction failure/);
    const reservation = db.prepare("SELECT workspace_root AS path, workspace_creation_pending AS pending, length(workspace_creation_token) AS tokenSize FROM conversations WHERE id = ?");
    const stored = reservation.get(parent.id);
    assert.ok(stored.path.startsWith(documents + path.sep));
    assert.equal(stored.pending, fault.pending);
    assert.equal(stored.tokenSize, 16);
    const entries = await readdir(stored.path, { withFileTypes: true });
    assert.equal(entries.length, fault.hasReceipt ? 1 : 0);
    if (fault.hasReceipt) {
      assert.ok(entries[0].isDirectory());
      assert.deepEqual(await readdir(path.join(stored.path, entries[0].name)), []);
    }
    assert.equal((await client.command("get_conversation_tree", { conversationId: child.id })).conversation.workspaceRoot ?? null, null);
    db.exec("DROP TRIGGER interrupt_creation");
    await client.command("delete_conversation", { conversationId: parent.id });
    assert.deepEqual(reservation.get(child.id), stored);
    killServer();
    const resumed = await reopen(west);
    const args = { conversationId: child.id };
    const reopened = await resumed.command("get_conversation_tree", args);
    assert.equal(reopened.conversation.workspaceRoot ?? null, fault.pending ? null : stored.path);
    const status = await resumed.command("create_workspace", { ...args, name: "Different name" });
    assert.equal(status.rootPath, stored.path);
    assert.deepEqual(await readdir(stored.path), []);
    assert.deepEqual(await readdir(path.dirname(stored.path)), [path.basename(stored.path)]);
    assert.deepEqual({ ...reservation.get(child.id) }, { path: stored.path, pending: 0, tokenSize: null });
  });
}

for (const action of ["rebind", "delete"]) {
  test(`abandoning a published reservation by ${action} removes only its receipt`, async (t) => {
    const { root, client, reopen, dbPath } = await freshProfile(t);
    const { id } = await newChat(client, "Abandoned reservation");
    const args = { conversationId: id };
    const db = new DatabaseSync(dbPath);
    deferCleanup(t, () => db.close());
    db.exec(`CREATE TRIGGER pause_creation ${afterWorkspacePublish} BEGIN SELECT RAISE(ABORT, 'published before abandoning'); END;`);
    const failed = await client.commandRaw("create_workspace", args);
    assert.match(failed.text, /published before abandoning/);
    const { workspace_root: reserved } = db.prepare("SELECT workspace_root FROM conversations WHERE id = ? AND workspace_creation_pending = 1").get(id);
    const entries = await readdir(reserved);
    assert.equal(entries.length, 1);
    await writeFile(path.join(reserved, "keep.txt"), "user material");
    db.exec("DROP TRIGGER pause_creation");
    if (action === "rebind") {
      const other = path.join(root, "explicitly opened");
      await mkdir(other);
      const bound = await client.command("bind_workspace", { ...args, workspaceRoot: other });
      assert.equal(bound.workspaceRoot, other);
      assert.equal(bound.cleanupError, undefined, "a released receipt reports no pending cleanup");
    } else {
      assert.equal(await client.command("delete_conversation", args), true);
    }
    await reopen();
    assert.deepEqual(await readdir(reserved), ["keep.txt"]);
    assert.equal(await readFile(path.join(reserved, "keep.txt"), "utf8"), "user material");
  });
}

for (const interrupted of ["before removing the receipt", "after removing the receipt"]) {
  test(`an abandoned receipt survives a failed cleanup commit ${interrupted}`, async (t) => {
    const { root, client, reopen, dbPath, killServer } = await freshProfile(t);
    const { id } = await newChat(client, "Interrupted release");
    const args = { conversationId: id };
    const db = new DatabaseSync(dbPath);
    deferCleanup(t, () => db.close());
    db.exec(`CREATE TRIGGER pause_creation ${afterWorkspacePublish} BEGIN SELECT RAISE(ABORT, 'published for release'); END;`);
    assert.match((await client.commandRaw("create_workspace", args)).text, /published for release/);
    const { workspace_root: old } = db.prepare("SELECT workspace_root FROM conversations WHERE id = ?").get(id);
    await writeFile(path.join(old, "keep.txt"), "keep this user file");
    db.exec("DROP TRIGGER pause_creation");
    const before = interrupted.startsWith("before");
    if (before) {
      db.exec("CREATE TRIGGER interrupt_release BEFORE DELETE ON abandoned_workspace_receipts BEGIN SELECT RAISE(ABORT, 'release interrupted'); END;");
    } else {
      // A deferred FK permits DELETE and real filesystem cleanup, then rejects COMMIT.
      db.exec("CREATE TABLE release_parent(id INTEGER PRIMARY KEY); CREATE TABLE release_fault(parent INTEGER REFERENCES release_parent(id) DEFERRABLE INITIALLY DEFERRED); CREATE TRIGGER interrupt_release AFTER DELETE ON abandoned_workspace_receipts BEGIN INSERT INTO release_fault VALUES(42); END;");
    }
    const newRoot = path.join(root, "new binding");
    await mkdir(newRoot);
    // The binding was committed: the switch succeeds and reports the pending cleanup.
    const released = await client.command("bind_workspace", { ...args, workspaceRoot: newRoot });
    assert.equal(released.workspaceRoot, newRoot);
    assert.equal(released.cleanupError?.code, "WKS-035");
    assert.match(released.cleanupError.message, /conversation change was saved/);
    assert.match(released.cleanupError.causes.join("\n"), before ? /release interrupted/ : /FOREIGN KEY/);
    assert.equal((await client.command("get_conversation_tree", args)).conversation.workspaceRoot, newRoot);
    assert.deepEqual({ ...db.prepare("SELECT path, length(token) AS bytes FROM abandoned_workspace_receipts").get() }, { path: old, bytes: 16 });
    const entries = await readdir(old);
    assert.equal(entries.length, before ? 2 : 1);
    assert.ok(entries.includes("keep.txt"));
    db.exec("DROP TRIGGER interrupt_release");
    if (!before) {
      db.exec("DROP TABLE release_fault; DROP TABLE release_parent;");
    }
    killServer();
    const resumed = await reopen();
    assert.equal((await resumed.command("get_workspace_status", args)).rootPath, newRoot);
    assert.equal(db.prepare("SELECT count(*) AS n FROM abandoned_workspace_receipts").get().n, 0);
    assert.deepEqual(await readdir(old), ["keep.txt"]);
    assert.equal(await readFile(path.join(old, "keep.txt"), "utf8"), "keep this user file");
  });
}

test("an unavailable volume keeps abandoned receipt ownership until the same directory returns", async (t) => {
  const { root, client, reopen, dbPath, killServer } = await freshProfile(t);
  const { id } = await newChat(client, "Temporarily unavailable");
  const args = { conversationId: id };
  const db = new DatabaseSync(dbPath);
  deferCleanup(t, () => db.close());
  db.exec(`CREATE TRIGGER pause_creation ${afterWorkspacePublish} BEGIN SELECT RAISE(ABORT, 'published before disconnection'); END;`);
  assert.match((await client.commandRaw("create_workspace", args)).text, /published before disconnection/);
  const { workspace_root: old } = db.prepare("SELECT workspace_root FROM conversations WHERE id = ?").get(id);
  await writeFile(path.join(old, "keep.txt"), "user material");
  db.exec("DROP TRIGGER pause_creation");
  const day = path.dirname(old);
  const away = path.join(root, "temporarily unavailable parent");
  await rename(day, away);
  const newRoot = path.join(root, "new binding");
  await mkdir(newRoot);
  const bound = await client.command("bind_workspace", { ...args, workspaceRoot: newRoot });
  assert.equal(bound.workspaceRoot, newRoot);
  assert.equal(bound.cleanupError?.code, "WKS-035");
  assert.equal((await client.command("get_conversation_tree", args)).conversation.workspaceRoot, newRoot);
  assert.equal(db.prepare("SELECT path FROM abandoned_workspace_receipts").get()?.path, old);
  await rename(away, day);
  killServer();
  await reopen();
  assert.deepEqual(await readdir(old), ["keep.txt"]);
  assert.equal(await readFile(path.join(old, "keep.txt"), "utf8"), "user material");
  assert.equal(db.prepare("SELECT count(*) AS n FROM abandoned_workspace_receipts").get().n, 0);
});

test("macOS preserves a staged reservation across a denied rename and removes it after its last owner is deleted", {
  skip: process.platform !== "darwin" && "uses the Darwin directory delete_child ACL",
}, async (t) => {
  const { documents, client, reopen, dbPath, killServer } = await freshProfile(t);
  const { id } = await newChat(client, "Cannot publish");
  const args = { conversationId: id };
  const db = new DatabaseSync(dbPath);
  deferCleanup(t, () => db.close());
  const base = path.join(documents, "noexp");
  await writeFile(base, "block initial provisioning");
  assert.ok((await client.commandRaw("create_workspace", args)).status >= 400);
  const { workspace_root: reserved } = db.prepare("SELECT workspace_root FROM conversations WHERE id = ?").get(id);
  const day = path.dirname(reserved);
  await rm(base);
  await mkdir(day, { recursive: true });
  const exec = promisify(execFile);
  await exec("chmod", ["+a", "everyone deny delete_child", day]);
  try {
    assert.ok((await client.commandRaw("create_workspace", args)).status >= 400);
    const [stage, ...other] = await readdir(day);
    assert.deepEqual(other, []);
    assert.match(stage, /^\.noexp-stage-/);
    assert.equal((await readdir(path.join(day, stage))).length, 1);
    const deleted = await client.commandRaw("delete_conversation", args);
    assert.equal(deleted.json?.code, "WKS-035");
    assert.equal(db.prepare("SELECT count(*) AS n FROM conversations WHERE id = ?").get(id).n, 0);
    assert.equal(db.prepare("SELECT path FROM abandoned_workspace_receipts").get().path, reserved);
  } finally {
    await exec("chmod", ["-N", day]);
  }
  killServer();
  await reopen();
  assert.deepEqual(await readdir(day), []);
  assert.equal(db.prepare("SELECT count(*) AS n FROM abandoned_workspace_receipts").get().n, 0);
});

test("an exchanged genuine receipt or a directory link cannot claim another reservation", async (t) => {
  const { client, dbPath } = await freshProfile(t);
  const db = new DatabaseSync(dbPath);
  deferCleanup(t, () => db.close());
  db.exec(`CREATE TRIGGER pause_both ${afterWorkspacePublish} BEGIN SELECT RAISE(ABORT, 'both directories published'); END;`);
  const chats = await Promise.all([newChat(client, "First receipt"), newChat(client, "Second receipt")]);
  const locations = [];
  for (const { id } of chats) {
    const failed = await client.commandRaw("create_workspace", { conversationId: id });
    assert.match(failed.text, /both directories published/);
    locations.push(db.prepare("SELECT workspace_root FROM conversations WHERE id = ? AND workspace_creation_pending = 1").get(id).workspace_root);
  }
  db.exec("DROP TRIGGER pause_both");
  const [a, b] = locations;
  const temp = a + "-exchange";
  await rename(a, temp);
  await rename(b, a);
  await rename(temp, b);
  for (const { id } of chats) {
    const refused = await client.commandRaw("create_workspace", { conversationId: id });
    assert.equal(refused.json?.code, "WKS-035");
  }
  await rename(a, temp);
  await symlink(b, a, process.platform === "win32" ? "junction" : "dir");
  const refused = await client.commandRaw("create_workspace", { conversationId: chats[0].id });
  assert.equal(refused.json?.code, "WKS-035");
  await unlink(a);
  await rename(b, a);
  await rename(temp, b);
  for (const [i, { id }] of chats.entries()) {
    await client.command("create_workspace", { conversationId: id });
    assert.deepEqual(await readdir(locations[i]), []);
  }
});

test("a redirected Documents alias uses its real destination and changing the alias never rebinds a chat", async (t) => {
  const { root, documents, client } = await freshProfile(t);
  const original = path.join(root, "Documents on another volume");
  const replacement = path.join(root, "Other documents");
  await rename(documents, original);
  await mkdir(replacement);
  await symlink(original, documents, process.platform === "win32" ? "junction" : "dir");
  const { id } = await newChat(client, "Redirected");
  const args = { conversationId: id };
  const created = await client.command("create_workspace", args);
  assert.equal(path.dirname(path.dirname(path.dirname(created.rootPath))), original);
  await unlink(documents);
  await symlink(replacement, documents, process.platform === "win32" ? "junction" : "dir");
  await client.command("set_conversation_permission", { ...args, mode: "collaborate" });
  await client.command("write_workspace_file", { ...args, relPath: "marker.txt", content: "original", expectedRevision: null });
  assert.equal(await readFile(path.join(created.rootPath, "marker.txt"), "utf8"), "original");
  assert.deepEqual(await readdir(replacement), []);
});

test("rebinding a side chat while Git creates a worktree keeps the new folder and the existing branch", async (t) => {
  const { client, root } = await freshProfile(t);
  const project = path.join(root, "project-a");
  const replacement = path.join(root, "project-b");
  const hooks = path.join(root, "hooks");
  await Promise.all([mkdir(project), mkdir(replacement), mkdir(hooks)]);
  const exec = promisify(execFile);
  const git = (...args) => exec("git", ["-C", project, ...args], {
    env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: path.join(root, "empty-gitconfig") },
  });
  await git("init", "--template=", "-b", "main");
  await git("config", "core.hooksPath", hooks);
  await writeFile(path.join(project, "tracked.txt"), "original repository");
  await git("add", "tracked.txt");
  await git("-c", "commit.gpgSign=false", "-c", "user.name=Workspace test",
    "-c", "user.email=workspace@example.test", "commit", "-m", "Initial contents");
  const branch = "retained";
  await git("branch", branch);
  const ref = (await git("rev-parse", `refs/heads/${branch}`)).stdout.trim();

  const barrier = net.createServer();
  barrier.listen(0, "127.0.0.1");
  await once(barrier, "listening");
  deferCleanup(t, () => new Promise((resolve) => barrier.close(resolve)));
  const hook = path.join(hooks, "post-checkout");
  await writeFile(hook, `#!/usr/bin/env node
const socket = require("node:net").connect(${barrier.address().port}, "127.0.0.1");
socket.resume();
socket.setTimeout(15000, () => { socket.destroy(); process.exitCode = 1; });
socket.on("error", () => { process.exitCode = 1; });
`);
  await chmod(hook, 0o755);

  const { id } = await newChat(client, "Directory race");
  await client.command("bind_workspace", { conversationId: id, workspaceRoot: project });
  const side = await client.command("fork_conversation", { conversationId: id });
  const ready = once(barrier, "connection", { signal: AbortSignal.timeout(10000) });
  const pending = client.commandRaw("create_git_worktree", { conversationId: id, branchName: branch });
  const [checkout] = await ready;
  const worktree = path.join(project, ".worktrees", branch);
  try {
    assert.equal(await readFile(path.join(worktree, "tracked.txt"), "utf8"), "original repository");
    await client.command("bind_workspace", { conversationId: side.id, workspaceRoot: replacement });
  } finally {
    checkout.end();
  }
  const result = await pending;
  assert.ok(result.status >= 400, `stale checkout returned HTTP ${result.status}`);
  assert.equal(result.json?.code, "WKS-033");
  for (const conversationId of [id, side.id]) {
    const { conversation } = await client.command("get_conversation_tree", { conversationId });
    assert.equal(await realpath(conversation.workspaceRoot), replacement);
    assert.equal(conversation.worktreePath ?? null, null);
  }
  await assert.rejects(stat(worktree), { code: "ENOENT" });
  const registrations = (await git("worktree", "list", "--porcelain", "-z")).stdout.split("\0");
  assert.equal(registrations.filter((entry) => entry.startsWith("worktree ")).length, 1);
  assert.equal((await git("rev-parse", `refs/heads/${branch}`)).stdout.trim(), ref);
  assert.equal(await readFile(path.join(project, "tracked.txt"), "utf8"), "original repository");
});
