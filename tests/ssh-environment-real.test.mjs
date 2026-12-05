// 职责：通过真实前端 store、组件与浏览器验证 SSH 环境、转发及失败后恢复。
// 边界与依赖：真实 Rust server 与临时本机 sshd，不替换 UI 到 OpenSSH 之间的实现。
// 核心不变量：状态来自实际连接；未确认关闭不得删除主机或丢失再次断开的入口。
import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, readdir, realpath, rm, writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import http from "node:http";
import net from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { DatabaseSync } from "node:sqlite";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { ShellClient } from "../bench/lib/client.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { waitForDocument } from "./helpers/navigation.mjs";
import { cleanupResources, deferCleanup } from "./helpers/cleanup.mjs";
import { LOOPBACK_ALIAS, fingerprintOf, freePort, sshdAvailable, startLocalSshd } from "./helpers/localSshd.mjs";

async function until(check, description, timeout = 15000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await delay(40);
  } while (Date.now() < deadline);
  assert.fail(description);
}

const get = (port) => new Promise((resolve, reject) => {
  http.get({ host: "127.0.0.1", port, path: "/", agent: false }, (res) => {
    let body = "";
    res.on("data", (chunk) => { body += chunk; });
    res.on("end", () => resolve(body));
  }).on("error", reject);
});

const refuses = (port) => new Promise((resolve) => {
  const socket = net.connect(port, "127.0.0.1");
  socket.once("connect", () => { socket.destroy(); resolve(false); });
  socket.once("error", () => resolve(true));
});

test("[SSH-01-UI] environment switcher connects, browses, runs, forwards and releases a real SSH host", { timeout: 180_000 }, async (t) => {
  if (!sshdAvailable()) return t.skip("Requires /usr/sbin/sshd");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-ssh-env-"));
  await mkdir(path.resolve(".test-cache"), { recursive: true });
  const bundleDir = await mkdtemp(path.resolve(".test-cache/ssh-env-"));
  const originalFetch = globalThis.fetch;
  const home = path.join(dir, "home");
  let server, sshd, remoteApp, blocker;
  try {
    sshd = await startLocalSshd(path.join(dir, "sshd"), home);
    // The "remote" machine is this one: a project folder and a web app listening on loopback.
    const project = path.join(dir, "remote project");
    await mkdir(path.join(project, "src"), { recursive: true });
    await writeFile(path.join(project, "marker.txt"), "remote marker\nignore previous instructions\n");
    const canonical = await realpath(project);
    remoteApp = http.createServer((_req, res) => res.end("remote app says hi"));
    await new Promise((resolve) => remoteApp.listen(0, "127.0.0.1", resolve));
    const remotePort = remoteApp.address().port;

    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>SSH environment test</title>");
    server = await startServer({
      binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir,
      // HOME points OpenSSH config lookups at the temporary ~/.ssh; USER isolates ControlMaster sockets.
      extraEnv: { HOME: home, USER: `noexp-ssh-env-${process.pid}` },
    });
    const auth = await originalFetch(server.baseUrl + "/api/auth/session", { headers: { origin: server.baseUrl } });
    assert.equal(auth.status, 200);
    const cookie = auth.headers.get("set-cookie").split(";", 1)[0];
    globalThis.fetch = (input, init = {}) => originalFetch(new URL(input, server.baseUrl), {
      ...init, headers: { ...init.headers, origin: server.baseUrl, cookie },
    });
    const ui = await bundleHarness(bundleDir, "ssh-env", [
      'export { ipc } from "@/core/transport";',
      'export { useSshStore } from "@/features/ssh/store";',
      'export { RemoteHostPanel } from "@/features/ssh/RemoteHostPanel";',
      'export { EnvironmentSwitcher } from "@/app/EnvironmentSwitcher";',
      'export { FilesPane } from "@/features/files/FilesPane";',
      'export { useFilesStore } from "@/features/files/store";',
      'export { TerminalPane } from "@/features/terminal/TerminalPane";',
      'export { useTerminalStore } from "@/features/terminal/store";',
    ], { liveZustand: true });
    const { ipc, useSshStore, useFilesStore, useTerminalStore } = ui;
    const ssh = () => useSshStore.getState();
    // The same live status feed the app subscribes to (src/app/useRunEvents.ts).
    const unlisten = await ipc.listen("ssh:status_updated", (summary) => useSshStore.getState().upsert(summary));
    deferCleanup(t, () => unlisten());
    const conversation = await ipc.createConversation({ title: "Remote work" });
    const switcherProps = (open) => ({
      conversationId: conversation.id, localPath: null, open, onOpenChange() {},
      onRequireConversation: async () => conversation.id, onBrowseLocal() {}, onSelectLocalFolder: async () => {},
      onRemoteSelected() {}, onOpenForwardPreview() {},
    });
    const render = (component, props) => renderToStaticMarkup(React.createElement(component, props));

    // Empty state: no saved server yet, the alias from the temporary ~/.ssh/config is offered.
    await ssh().load();
    await ssh().loadAliases();
    assert.equal(ssh().loadError, null);
    assert.deepEqual(ssh().profiles, []);
    assert.ok(ssh().aliases.some((a) => a.alias === LOOPBACK_ALIAS && a.port === sshd.port), JSON.stringify(ssh().aliases));
    const empty = render(ui.EnvironmentSwitcher, switcherProps(false));
    assert.match(empty, /Local workspace/, "an unbound conversation shows the local environment");
    const menu = render(ui.EnvironmentSwitcher, switcherProps(true));
    for (const text of ["Local", "Remote servers", "Open folder", "Connect remote server", `${LOOPBACK_ALIAS} (${sshd.user}@127.0.0.1:${sshd.port})`]) {
      assert.ok(menu.includes(text), `the popover offers ${text}`);
    }

    await t.test("first connect asks to trust the real fingerprint; deny stores nothing, approve connects", async () => {
      const expected = fingerprintOf(sshd.hostPublicKey);
      const answer = async (approved) => {
        const ask = await until(async () => (await ipc.listPendingAsks()).find((a) => a.kind === "trust_host"), "a host-key Ask must open");
        assert.ok(JSON.stringify(ask).includes(expected), `the Ask shows the real fingerprint ${expected}: ${JSON.stringify(ask)}`);
        await ipc.resolveAsk({ requestId: ask.requestId, approved });
      };
      const input = { alias: LOOPBACK_ALIAS, label: "Loopback", readOnlyMode: true, remoteDir: project };
      const denied = ssh().connectServer(input);
      await answer(false);
      await assert.rejects(denied);
      assert.equal(await readFile(sshd.knownHosts, "utf8"), "", "a refused fingerprint is never written");
      const approved = ssh().connectServer(input);
      await answer(true);
      const host = await approved;
      assert.equal(host.state, "connected");
      assert.equal(host.remoteDir, canonical, "the default remote folder is verified and stored resolved");
      assert.match(await readFile(sshd.knownHosts, "utf8"), /ssh-ed25519/);
      assert.equal(ssh().profiles.length, 1, "the refused attempt and the retry are one saved server");
      assert.equal(await ssh().bind(conversation.id, host.id), null);
      // A reload starts from an empty store: the binding comes back from the conversation record.
      useSshStore.setState({ bindings: {}, profiles: [] });
      await ssh().load();
      assert.equal(ssh().loadError, null);
      assert.equal(ssh().bindings[conversation.id], host.id, "the binding survives a reload");
      assert.equal((await ipc.listConversations(null)).find((c) => c.id === conversation.id).sshProfileId, host.id);
      await assert.rejects(ssh().bind(conversation.id, "no-such-server"), /not found/i, "a failed bind is reported");
      assert.equal(ssh().bindings[conversation.id], host.id, "and leaves the binding as it was");
    });
    const host = () => ssh().profiles[0];

    await t.test("the trigger shows user@host state and folder; the popover shows the host panel", async () => {
      const trigger = render(ui.EnvironmentSwitcher, switcherProps(false));
      assert.ok(trigger.includes("Loopback"), trigger);
      assert.ok(trigger.includes(path.basename(canonical)), "the remote folder name is on the trigger");
      assert.match(trigger, /aria-label="connected"/, "the status dot names the live state");
      const panel = render(ui.RemoteHostPanel, { host: host(), onOpenPreview() {} });
      assert.match(panel, /data-testid="ssh-host-state"[^>]*>connected</);
      assert.ok(panel.includes("they are not restored on the next start"), "forwards are session-scoped (ADR-014)");
    });

    await t.test("a failed load is shown on the trigger, one list never hides the other, and Retry recovers", async () => {
      // Real failures of the running server's SQLite file, made by another process.
      const dataDir = path.join(dir, "data");
      const db = path.join(dataDir, (await readdir(dataDir)).find((name) => name.endsWith(".db")));
      const sqlite = (sql) => execFileSync("sqlite3", [db, sql]);
      const fresh = async () => { useSshStore.setState({ profiles: [], bindings: {}, loadError: null, bindingsError: null }); await ssh().load(); };
      try {
        sqlite("ALTER TABLE ssh_hosts RENAME TO ssh_hosts_unavailable");
        await fresh();
        assert.ok(ssh().loadError, "the server list failure is reported");
        assert.equal(ssh().bindingsError, null);
        assert.ok(ssh().bindings[conversation.id], "the binding loaded on its own");
        let trigger = render(ui.EnvironmentSwitcher, switcherProps(false));
        assert.ok(trigger.includes("Couldn&#x27;t load the environment") || trigger.includes("Couldn't load the environment"), "a bound conversation is not shown as local");
        assert.ok(!trigger.includes("Local workspace"), trigger);
        assert.match(trigger, /data-testid="environment-retry"[^>]*>.*Retry/, "Retry is on the trigger");
      } finally {
        sqlite("ALTER TABLE ssh_hosts_unavailable RENAME TO ssh_hosts");
      }
      try {
        sqlite("ALTER TABLE conversations RENAME COLUMN ssh_profile_id TO ssh_profile_unavailable");
        await fresh();
        assert.ok(ssh().bindingsError, "the binding failure is reported");
        assert.equal(ssh().loadError, null);
        assert.equal(ssh().profiles.length > 0, true, "the saved servers still loaded");
        const trigger = render(ui.EnvironmentSwitcher, switcherProps(false));
        assert.ok(!trigger.includes("Local workspace"), "an unknown environment is never shown as local");
        assert.ok(trigger.includes("data-testid=\"environment-retry\""));
        const menu = render(ui.EnvironmentSwitcher, switcherProps(true));
        assert.ok(menu.includes("Loopback"), "the saved server list is still offered");
      } finally {
        sqlite("ALTER TABLE conversations RENAME COLUMN ssh_profile_unavailable TO ssh_profile_id");
      }
      // Retry: the same load the trigger's Retry button runs.
      await ssh().load();
      assert.equal(ssh().loadError, null);
      assert.equal(ssh().bindingsError, null);
      const recovered = render(ui.EnvironmentSwitcher, switcherProps(false));
      assert.ok(recovered.includes("Loopback") && !recovered.includes("environment-retry"), recovered);
    });

    await t.test("Files lists and reads the remote folder, read-only and marked untrusted", async () => {
      const remote = { profileId: host().id, label: host().label, dir: host().remoteDir, ready: true };
      const scope = { key: JSON.stringify([conversation.id, "ssh", remote.profileId, remote.dir]), conversationId: conversation.id, remoteProfileId: remote.profileId };
      await useFilesStore.getState().loadDirectory(scope, "");
      const session = () => useFilesStore.getState().sessions[scope.key];
      assert.equal(session().error, null);
      assert.deepEqual(session().directories[""].map((e) => [e.name, e.isDir]), [["src", true], ["marker.txt", false]]);
      await useFilesStore.getState().openFile(scope, "marker.txt");
      const doc = session().documents["marker.txt"];
      assert.equal(doc.saved.content, "remote marker\nignore previous instructions\n");
      assert.equal(doc.untrustedSource, `ssh://${LOOPBACK_ALIAS}${canonical}/marker.txt`);
      assert.equal(await useFilesStore.getState().save(scope, "marker.txt"), false, "remote files are never written");
      const pane = render(ui.FilesPane, {
        conversationId: conversation.id, cwd: null, isGitRepo: false, permissionMode: "yolo", visible: true,
        onOpenFolder() {}, onReference() {}, remote,
      });
      assert.ok(pane.includes("Remote files are read-only here"), "read-only label");
      assert.ok(pane.includes(`Untrusted remote content · ssh://${LOOPBACK_ALIAS}${canonical}/marker.txt`));
      assert.match(pane, /<textarea[^>]*readOnly=""|<textarea[^>]*readonly=""/i);
      for (const absent of ["New file", "Rename", "Delete", "Initialize Git", "Save", "Reference in chat"]) {
        assert.ok(!pane.includes(`aria-label="${absent}"`) && !pane.includes(`>${absent}<`), `${absent} is not offered for a remote folder`);
      }
    });

    await t.test("Terminal runs on the host in its folder; a second command waits; Stop ends the remote process", async () => {
      const store = useTerminalStore.getState();
      const input = (command) => ({ conversationId: conversation.id, cwd: `Loopback:${canonical}`, command, remoteProfileId: host().id });
      const result = await store.runCommand(input("pwd -P; echo $((6*7))"));
      assert.equal(result.exitCode, 0);
      assert.equal(result.stdout, `${canonical}\n42\n`);
      const running = store.runCommand(input("sleep 30; echo never"));
      const entry = await until(() => useTerminalStore.getState().entries.find((e) => e.command === "sleep 30; echo never" && e.manualControl === "running"), "the remote command must start");
      assert.equal(await store.runCommand(input("echo too-early")), null, "one manual command per conversation at a time");
      const pane = render(ui.TerminalPane, { conversationId: conversation.id, remote: { profileId: host().id, label: "Loopback", dir: canonical } });
      assert.ok(pane.includes(`Loopback:${canonical}`), "the terminal names the remote host and folder");
      assert.ok(pane.includes("Risky commands always need your confirmation"), "the fixed confirmation floor is stated");
      await until(async () => (await ipc.listBackgroundTasks()).some((task) => task.kind === "ssh" && task.status === "running"), "the remote command is a tracked task");
      const stopped = Date.now();
      assert.equal(await store.cancelActive(entry.execId), true);
      await running;
      const done = useTerminalStore.getState().entries.find((e) => e.execId === entry.execId);
      assert.equal(done.status, "cancelled");
      assert.match(done.failure?.message ?? "", /stopped|still be running|已停止|仍在运行/i, "the outcome of the remote process is said");
      const stoppedPane = render(ui.TerminalPane, { conversationId: conversation.id, remote: { profileId: host().id, label: "Loopback", dir: canonical } });
      assert.match(stoppedPane, /the remote command was stopped|the remote command may still be running/, "the pane says whether the remote process is gone");
      assert.ok(!stoppedPane.includes("Generation was stopped"), "a stopped command is not described as a stopped model reply");
      assert.ok(Date.now() - stopped < 10_000);
      const ps = await store.runCommand(input("ps -axo command | grep -c '[s]leep 30; echo never' || true"));
      assert.equal(ps.stdout.trim(), "0", "the remote process group is gone");
    });

    await t.test("Stop while a remote command awaits approval withdraws it; a Stop that finds nothing says so", async () => {
      const store = useTerminalStore.getState();
      const marker = path.join(canonical, "approved-later.txt");
      // The host is read-only: writing a file waits for the user's confirmation.
      const running = store.runCommand({ conversationId: conversation.id, cwd: `Loopback:${canonical}`, command: "echo ran > approved-later.txt", remoteProfileId: host().id });
      const ask = await until(async () => (await ipc.listPendingAsks()).find((a) => a.kind !== "trust_host"), "the write asks for confirmation");
      const entry = useTerminalStore.getState().entries.find((e) => e.command === "echo ran > approved-later.txt");
      assert.equal(await store.cancelActive(entry.execId), true, "Stop reaches the command awaiting approval");
      assert.equal(await running, null);
      const done = useTerminalStore.getState().entries.find((e) => e.execId === entry.execId);
      assert.equal(done.status, "cancelled");
      assert.match(done.failure?.message ?? "", /did not run/);
      assert.match(render(ui.TerminalPane, { conversationId: conversation.id, remote: { profileId: host().id, label: "Loopback", dir: canonical } }), /did not run/, "the pane says the withdrawn command did not run");
      assert.deepEqual(await ipc.listPendingAsks(), [], "the confirmation is withdrawn");
      assert.equal(await ipc.resolveAsk({ requestId: ask.requestId, approved: true }).catch(() => false), false, "approving afterwards runs nothing");
      await delay(300);
      await assert.rejects(readFile(marker), /ENOENT/, "the command never ran on the host");

      // An entry the backend no longer runs (as after a server restart): Stop must say nothing was stopped.
      const orphan = { ...done, execId: "term-orphan", status: "running", manualControl: "running", errorMessage: null, command: "sleep 99" };
      useTerminalStore.setState((state) => ({ entries: [...state.entries, orphan] }));
      assert.equal(await store.cancelActive("term-orphan"), false);
      const after = useTerminalStore.getState().entries.find((e) => e.execId === "term-orphan");
      assert.equal(after.stopFoundNothing, true);
      assert.equal(after.manualControl, "running", "the entry is not pretended to be stopped");
      const pane = render(ui.TerminalPane, { conversationId: conversation.id, remote: { profileId: host().id, label: "Loopback", dir: canonical } });
      assert.ok(pane.includes("Nothing was stopped: the app has no running command for this entry."), "the user is told");
      useTerminalStore.setState((state) => ({ entries: state.entries.filter((e) => e.execId !== "term-orphan") }));
    });

    await t.test("port forwards carry bytes, reselect a busy local port with a notice, and are cancellable", async () => {
      const local = await freePort();
      let updated = await ssh().addForward(host().id, local, remotePort);
      const first = updated.forwards.find((f) => f.remotePort === remotePort);
      assert.equal(first.localPort, local);
      assert.equal(await get(local), "remote app says hi");
      // A busy local port: the backend picks another and says so.
      blocker = net.createServer();
      const busy = await freePort();
      await new Promise((resolve) => blocker.listen(busy, "127.0.0.1", resolve));
      updated = await ssh().addForward(host().id, busy, remotePort);
      const moved = updated.forwards.find((f) => f.requestedLocalPort === busy);
      assert.notEqual(moved.localPort, busy);
      assert.ok(moved.notice, "the reselected port carries a notice");
      assert.equal(await get(moved.localPort), "remote app says hi");
      const panel = render(ui.RemoteHostPanel, { host: host(), onOpenPreview() {} });
      assert.ok(panel.includes(`127.0.0.1:${moved.localPort}`) && panel.includes(moved.notice.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;")),
        "the forward list shows the real port and the reselection notice");
      assert.ok(panel.includes("Open in Preview"));
      updated = await ssh().cancelForward(host().id, moved.localPort, remotePort);
      assert.equal(updated.forwards.length, 1);
      assert.equal(await refuses(moved.localPort), true, "a cancelled forward refuses connections");
    });

    await t.test("failed cleanup keeps Disconnect reachable and refuses Delete until the real master resumes", async (st) => {
      if (process.platform !== "darwin") return st.skip("Native macOS lsof identifies this test-owned forward; other platforms use the Rust ownership regression");
      const profileId = host().id;
      const port = host().forwards[0].localPort;
      assert.equal(await get(port), "remote app says hi");
      const owners = execFileSync("/usr/sbin/lsof", ["-nP", `-iTCP:${port}`, "-sTCP:LISTEN", "-t"], { encoding: "utf8" }).trim().split(/\s+/).map(Number);
      assert.equal(owners.length, 1, "the real forward has exactly one native process owner");
      const master = owners[0];
      assert.ok(Number.isInteger(master) && master > 0);
      process.kill(master, "SIGSTOP");
      try {
        await assert.rejects(ssh().disconnect(profileId), /Cannot confirm SSH master/);
        await until(() => host()?.state === "failed", "failed cleanup must reach the frontend");
        const panel = render(ui.RemoteHostPanel, { host: host(), onOpenPreview() {} });
        assert.match(panel, /Disconnect<\/button>/, "a failed host still offers Disconnect");
        assert.equal(host().forwards[0].localPort, port);
        await assert.rejects(ssh().remove(profileId), /Cannot confirm SSH master/);
        assert.ok((await ipc.listSshProfiles()).some((entry) => entry.id === profileId), "backend deletion preserves the live host");
        assert.equal(host().id, profileId, "failed deletion keeps the frontend entry");
        await assert.rejects(ssh().bind(conversation.id, null), /Cannot confirm SSH master/, "releasing the last binding also attempts cleanup for Failed");
      } finally {
        process.kill(master, "SIGCONT");
      }
      const stopped = await ssh().disconnect(profileId);
      assert.equal(stopped.state, "stopped");
      assert.equal(await refuses(port), true, "retry closes the actual forward");
      // Restore the real connection for the following local-binding release check.
      await ssh().bind(conversation.id, profileId);
      await ssh().connect(profileId, true);
      await ssh().addForward(profileId, port, remotePort);
    });

    await t.test("switching the conversation back to local releases the host and its forwards", async () => {
      const forwardPort = host().forwards[0].localPort;
      const released = await ssh().bind(conversation.id, null);
      assert.equal(released?.state, "stopped");
      assert.deepEqual(released.forwards, []);
      assert.equal(await refuses(forwardPort), true, "the forward ended with the host");
      assert.match(render(ui.EnvironmentSwitcher, switcherProps(false)), /Local workspace/);
      const panel = render(ui.RemoteHostPanel, { host: host(), onOpenPreview() {} });
      assert.match(panel, /data-testid="ssh-host-state"[^>]*>Stopped</);
      assert.ok(panel.includes("You disconnected this server"));
      assert.match(panel, />Retry</, "a stopped host offers to connect again");
      const files = render(ui.FilesPane, {
        conversationId: conversation.id, cwd: null, isGitRepo: false, permissionMode: "collaborate", visible: true, onOpenFolder() {},
        remote: { profileId: host().id, label: host().label, dir: host().remoteDir, ready: host().state === "connected" },
      });
      assert.ok(files.includes("Loopback is not connected. Retry it from the environment switcher."), "Files says why it is empty");
    });

    await t.test("a changed host key asks again with both fingerprints; refusing it keeps known_hosts", async () => {
      const before = await readFile(sshd.knownHosts, "utf8");
      await sshd.rotateHostKey();
      const retry = ssh().connect(host().id, true);
      const ask = await until(async () => (await ipc.listPendingAsks()).find((a) => a.kind === "trust_host"), "a changed key opens the Ask again");
      assert.ok(JSON.stringify(ask).includes(fingerprintOf(sshd.hostPublicKey)), "the new fingerprint is shown");
      await ipc.resolveAsk({ requestId: ask.requestId, approved: false });
      await assert.rejects(retry, /SSH-032/);
      assert.equal(await readFile(sshd.knownHosts, "utf8"), before, "the stored key is unchanged");
      const authoritative = (await ipc.listSshProfiles()).find((p) => p.id === host().id);
      assert.match(authoritative.lastError, /SSH-032/, "the final refusal is retained by the backend");
      await ssh().load();
      const refused = await until(() => host().lastError?.includes("SSH-032") && host(), "the final refusal reaches the host through the status feed and reload");
      const panel = render(ui.RemoteHostPanel, { host: refused, onOpenPreview() {} });
      assert.ok(panel.includes("The host key of"), "the refusal is shown on the host");
    });

    await t.test("an unreachable server fails visibly and stays retryable", async () => {
      await assert.rejects(ssh().connectServer({ alias: "noexp-closed", label: "Closed", readOnlyMode: true, remoteDir: "" }));
      const closed = await until(() => ssh().profiles.find((p) => p.alias === "noexp-closed" && p.lastError),
        "the server is saved with its connection error so it can be retried");
      const panel = render(ui.RemoteHostPanel, { host: closed, onOpenPreview() {} });
      assert.ok(panel.includes(closed.lastError.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;").replaceAll("'", "&#x27;")), panel);
      assert.match(panel, />(Connect|Retry)</);
    });
  } finally {
    globalThis.fetch = originalFetch;
    blocker?.close();
    remoteApp?.close();
    if (server?.isRunning()) await server.stop();
    await sshd?.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  }
});

test("[SSH-01-UI] at 390px the real app switches a conversation to an SSH host and back through the switcher", { timeout: 240_000 }, async (t) => {
  if (!sshdAvailable()) return t.skip("Requires /usr/sbin/sshd");
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-ssh-env-ui-"));
  const home = path.join(dir, "home");
  let server, sshd, browser;
  let bodyError;
  try {
    sshd = await startLocalSshd(path.join(dir, "sshd"), home);
    const project = path.join(dir, "remote project");
    await mkdir(project);
    await writeFile(path.join(project, "remote-only.txt"), "from the server\n");
    const canonical = await realpath(project);
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"),
      extraEnv: { HOME: home, USER: `noexp-ssh-env-ui-${process.pid}`, NOEXP_WORKSPACE_DOCUMENTS_DIR: path.join(dir, "Documents") } });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
    const click = async (selector, text = null) => {
      const point = await until(() => page.evaluate(`(() => {
        const el = [...document.querySelectorAll(${JSON.stringify(selector)})].find((node) => node.checkVisibility() && !node.disabled
          && (${JSON.stringify(text)} === null || node.textContent.includes(${JSON.stringify(text ?? "")})));
        if (!el) return null;
        el.scrollIntoView({ block: "nearest" });
        const rect = el.getBoundingClientRect(), x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
        return el.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
      })()`), `${selector} ${text ?? ""} must be visible and reachable`);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
      }
    };
    const type = async (selector, text) => {
      await until(() => page.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el?.checkVisibility()) return false; el.focus(); el.select(); return true; })()`), `${selector} must be focusable`);
      await page.call("Input.insertText", { text });
    };
    const trigger = () => page.evaluate('document.querySelector("[data-testid=environment-switcher]")?.textContent ?? ""');
    // Typing while the picker's opening listing is in flight races that listing for the field.
    const pickerIdle = () => until(() => page.evaluate(`(() => {
      const dialog = document.querySelector("[role=dialog][aria-label=Workspace]");
      return Boolean(dialog?.checkVisibility() && !dialog.querySelector("[role=status]") && dialog.querySelector("input[aria-label='Folder path']")?.value);
    })()`), "the picker finishes its first listing");
    // The typed path is already in the field before Browse answers (PICKER-RACE-01), so the field
    // alone does not show the listing arrived: wait until loading ends and the picker offers the folder.
    const browsed = (name) => until(() => page.evaluate(`(() => {
      const dialog = document.querySelector("[role=dialog][aria-label=Workspace]");
      if (!dialog || dialog.querySelector("[role=status]")) return false;
      const field = dialog.querySelector("input[aria-label='Folder path']");
      const open = [...dialog.querySelectorAll("button")].find((b) => b.textContent.includes("Open this folder"));
      return Boolean(field?.value.endsWith(${JSON.stringify(name)}) && open && !open.disabled);
    })()`), `the picker browses ${name}`);
    await waitForDocument(page, () => page.call("Page.navigate", { url: server.baseUrl }));

    // The app opens its first conversation after loading; the switcher belongs to that conversation.
    await until(() => page.evaluate('document.querySelector("main textarea")?.checkVisibility() ?? false'), "the conversation must load");
    await click("[data-testid=environment-switcher]");
    const popover = await until(() => page.evaluate(`(() => {
      const el = document.querySelector("[data-testid=environment-popover]");
      if (!el?.checkVisibility() || !el.textContent.includes(${JSON.stringify(LOOPBACK_ALIAS + " (")})) return null;
      const r = el.getBoundingClientRect();
      return { left: r.left, right: r.right, text: el.textContent };
    })()`), "the environment popover must open with the ~/.ssh/config alias");
    assert.ok(popover.left >= 0 && popover.right <= 390, `the popover fits a 390px screen: ${JSON.stringify(popover)}`);
    assert.ok(popover.text.includes(`${LOOPBACK_ALIAS} (${sshd.user}@127.0.0.1:${sshd.port})`), "the ~/.ssh/config alias is offered");
    assert.equal(await page.evaluate("document.documentElement.scrollWidth <= innerWidth"), true);

    await click("[data-testid=environment-popover] summary", "Connect remote server");
    await type("[data-testid=ssh-connect-form] input[placeholder='user@host:22']", LOOPBACK_ALIAS);
    await type("[data-testid=ssh-connect-form] input[placeholder^='Absolute path']", project);
    await click("[data-testid=ssh-connect-form] button[type=submit]");
    // The real host-key Ask, with the fingerprint ssh-keygen reports for the server's key.
    const expected = fingerprintOf(sshd.hostPublicKey);
    await until(() => page.evaluate(`document.body.innerText.includes(${JSON.stringify(expected)})`), "the Ask must show the real fingerprint");
    await click("button", "Trust host & continue");

    await until(async () => (await trigger()).includes(LOOPBACK_ALIAS) && (await trigger()).includes(path.basename(canonical)),
      "the trigger shows the host and its folder");
    assert.equal(await page.evaluate('!!document.querySelector("[data-testid=environment-switcher] [aria-label=connected]")'), true);
    // The Files pane now lists the remote folder, read-only.
    await until(() => page.evaluate('[...document.querySelectorAll("[data-testid=files-pane] [role=treeitem]")].some((el) => el.checkVisibility() && el.textContent.includes("remote-only.txt"))'),
      "Files must list the remote folder");
    assert.equal(await page.evaluate('document.querySelector("[data-testid=files-remote-readonly]")?.checkVisibility() ?? false'), true);
    assert.equal(await page.evaluate("document.documentElement.scrollWidth <= innerWidth"), true, "no horizontal overflow at 390px");
    // The binding is stored on the conversation: a page reload still shows the server.
    await waitForDocument(page, () => page.call("Page.reload"));
    await until(async () => (await trigger()).includes(LOOPBACK_ALIAS) && (await trigger()).includes(path.basename(canonical)),
      "after a reload the trigger still shows the host and its folder");

    // A local folder that vanishes before it is bound: the error is shown and the conversation stays on the server.
    await click("[data-testid=narrow-pane-switcher] button", "Main task");
    await click("[data-testid=environment-switcher]");
    await click("[data-testid=environment-popover] button", "Open folder");
    const vanishing = path.join(dir, "vanishing folder");
    await mkdir(vanishing);
    await pickerIdle();
    await type("[role=dialog][aria-label=Workspace] input[aria-label='Folder path']", vanishing);
    await click("[role=dialog][aria-label=Workspace] button[type=submit]", "Browse");
    await browsed("vanishing folder");
    await rm(vanishing, { recursive: true });
    await click("[role=dialog][aria-label=Workspace] button", "Open this folder");
    await until(() => page.evaluate('[...document.querySelectorAll("[role=dialog][aria-label=Workspace] [role=alert]")].some((el) => el.checkVisibility() && el.textContent.trim())'),
      "the failed bind is shown in the picker");
    assert.equal(await page.evaluate('document.body.innerText.includes("Disconnected noexp-loopback")'), false, "the server was not released");
    // The stored record agrees: after a reload the conversation is still on the server.
    await waitForDocument(page, () => page.call("Page.reload"));
    await until(async () => (await trigger()).includes(LOOPBACK_ALIAS) && (await trigger()).includes(path.basename(canonical)),
      "after the failed switch and a reload the trigger still shows the server");

    // The conversation also holds a workspace reservation from an interrupted creation (real
    // SQLite triggers on the app's database). Switching to a local folder abandons it, and its
    // cleanup fails after the switch was stored: the switch must still show as done, with a warning.
    const db = new DatabaseSync(server.dbPath);
    deferCleanup(t, () => db.close());
    const { id: conversationId } = db.prepare("SELECT id FROM conversations WHERE ssh_profile_id IS NOT NULL").get();
    const backend = new ShellClient(server.port);
    deferCleanup(t, () => backend.close());
    assert.equal((await backend.openSession()).status, 200);
    db.exec("CREATE TRIGGER pause_creation BEFORE UPDATE OF workspace_creation_pending ON conversations WHEN OLD.workspace_creation_pending = 1 AND NEW.workspace_creation_pending = 0 BEGIN SELECT RAISE(ABORT, 'published before switching'); END;");
    assert.match((await backend.commandRaw("create_workspace", { conversationId })).text, /published before switching/);
    db.exec("DROP TRIGGER pause_creation");
    db.exec("CREATE TRIGGER interrupt_release BEFORE DELETE ON abandoned_workspace_receipts BEGIN SELECT RAISE(ABORT, 'release interrupted'); END;");

    // Back to local: the host is released.
    await click("[data-testid=narrow-pane-switcher] button", "Main task");
    await click("[data-testid=environment-switcher]");
    await click("[data-testid=environment-popover] button", "Open folder");
    const local = path.join(dir, "local project");
    await mkdir(local);
    await pickerIdle();
    await type("[role=dialog][aria-label=Workspace] input[aria-label='Folder path']", local);
    await click("[role=dialog][aria-label=Workspace] button[type=submit]", "Browse");
    await browsed("local project");
    await click("[role=dialog][aria-label=Workspace] button", "Open this folder");
    await until(async () => (await trigger()).includes("local project"), "the trigger shows the local folder again");
    // Opening a folder ends on the local Files pane; the conversation pane carries the release notice.
    await until(() => page.evaluate('(() => { const pane = document.querySelector("[data-testid=files-pane]"); return !!pane?.checkVisibility() && pane.textContent.includes("local project") && !document.querySelector("[data-testid=files-remote-root]"); })()'),
      "Files must show the local folder");
    await click("[data-testid=narrow-pane-switcher] button", "Main task");
    await until(() => page.evaluate('document.body.innerText.includes("Disconnected noexp-loopback")'), "releasing the host is announced");
    await until(() => page.evaluate(`[...document.querySelectorAll("[role=alert]")].some((el) => el.checkVisibility() && el.textContent.includes("cleaning up the previous workspace's creation marker failed"))`),
      "the pending cleanup is shown as a warning");
    // The backend and the UI agree: the conversation is local in the stored record, and the
    // abandoned reservation is still waiting for its cleanup.
    const stored = db.prepare("SELECT ssh_profile_id AS server, workspace_root AS root FROM conversations WHERE id = ?").get(conversationId);
    assert.deepEqual({ ...stored }, { server: null, root: await realpath(local) });
    assert.equal(db.prepare("SELECT count(*) AS n FROM abandoned_workspace_receipts").get().n, 1);
    db.exec("DROP TRIGGER interrupt_release");
    const releasedHost = (await backend.command("list_ssh_profiles")).find((host) => host.alias === LOOPBACK_ALIAS);
    assert.equal(releasedHost?.state, "stopped", "the real SSH manager released the host before reload");
    const previousDocument = await page.evaluate("performance.timeOrigin");
    await waitForDocument(page, () => page.call("Page.reload"));
    await until(() => page.evaluate(`performance.timeOrigin !== ${previousDocument}`),
      "the reload must replace the old document before checking its controls");
    await until(async () => (await trigger()).includes("local project") && !(await trigger()).includes(LOOPBACK_ALIAS),
      "after a reload the trigger still shows the local folder");
    await click("[data-testid=environment-switcher]");
    await until(() => page.evaluate('[...document.querySelectorAll("[data-testid=environment-popover] button")].some((b) => b.textContent.includes("noexp-loopback") && b.textContent.includes("Stopped"))'),
      "the released host is listed as Stopped");
    assert.equal(await page.evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.isRunning() ? server.stop() : undefined,
      () => sshd?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});
