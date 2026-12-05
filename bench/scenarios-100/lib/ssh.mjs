// 职责：验证真实 SSH 转发在服务重启后不会自动恢复。
// 边界与依赖：只复用临时本机 sshd 与 release 服务，密钥和配置均在临时 HOME。
// 核心不变量：先证明转发确实传递随机字节，再证明重启保留主机但关闭转发端口。
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { startLocalSshd, sshdAvailable, LOOPBACK_ALIAS, freePort, fingerprintOf } from "../../../tests/helpers/localSshd.mjs";
import { cleanupResources } from "../../../tests/helpers/cleanup.mjs";
import { until } from "../../../tests/helpers/chromium.mjs";
import { startServer } from "../../lib/server.mjs";
import { connect } from "../../lib/client.mjs";
import { record } from "./execution.mjs";
import { unavailable } from "./probes.mjs";

const refuses = port => new Promise((resolve, reject) => {
  const socket = net.connect(port, "127.0.0.1");
  socket.once("connect", () => { socket.destroy(); resolve(false); });
  socket.once("error", error => error.code === "ECONNREFUSED" ? resolve(true) : reject(error));
});
export async function forwardRestart(ctx) {
  if (!sshdAvailable()) return unavailable("没有本机 /usr/sbin/sshd；不连接用户远端主机")(ctx);
  const cleanups = [], home = path.join(ctx.scratch, "home");
  let failure, result;
  try {
    const sshd = await startLocalSshd(path.join(ctx.scratch, "sshd"), home);
    cleanups.push(() => sshd.stop());
    const nonce = randomUUID(), peer = http.createServer((_req, res) => res.end(nonce));
    await new Promise(resolve => peer.listen(0, "127.0.0.1", resolve));
    cleanups.push(() => new Promise((resolve, reject) => peer.close(error => error ? reject(error) : resolve())));
    const options = { binary: process.env.NOEXP_SERVER_BIN, dataDir: path.join(ctx.scratch, "app"), distDir: process.env.NOEXP_TEST_DIST_DIR,
      extraEnv: { HOME: home, USER: `noexp-bench100-ssh-${process.pid}` } };
    const first = await startServer(options); cleanups.push(() => first.stop());
    const client = await connect(first, null); cleanups.push(() => client.close());
    const saved = await client.command("save_ssh_profile", { profile: { id: "", alias: LOOPBACK_ALIAS, label: "Isolated loopback", readOnlyMode: true, remoteDir: null, updatedAt: new Date().toISOString() } });
    const connecting = client.command("connect_ssh_profile", { profileId: saved.id, readOnlyMode: true });
    // Attach a handler before awaiting the approval to avoid an unhandled rejected connection.
    const connected = connecting.then(value => ({ value }), error => ({ error }));
    const ask = await until(async () => (await client.command("list_pending_asks")).find(item => item.kind === "trust_host"), "real host-key approval");
    assert.ok(JSON.stringify(ask).includes(fingerprintOf(sshd.hostPublicKey)));
    await client.command("resolve_ask", { requestId: ask.requestId, approved: true, note: null });
    const outcome = await connected; if (outcome.error) throw outcome.error;
    assert.equal(outcome.value.state, "connected");
    const forwarded = await client.command("add_ssh_port_forward", { profileId: saved.id, localPort: await freePort(), remotePort: peer.address().port });
    assert.equal(forwarded.forwards.length, 1);
    const port = forwarded.forwards[0].localPort;
    assert.equal(await (await fetch(`http://127.0.0.1:${port}`, { signal: AbortSignal.timeout(5000) })).text(), nonce);
    await client.close(); await first.stop();
    await until(() => refuses(port), "shutdown closes the actual forwarding socket");
    const second = await startServer(options); cleanups.push(() => second.stop());
    const restarted = await connect(second, null); cleanups.push(() => restarted.close());
    const profiles = await restarted.command("list_ssh_profiles");
    assert.equal(profiles.length, 1);
    assert.equal(profiles[0].id, saved.id);
    assert.equal(profiles[0].state, "disconnected");
    assert.deepEqual(profiles[0].forwards, []);
    assert.equal(await refuses(port), true);
    result = { ...await record(ctx, { forwarded, afterRestart: profiles, portClosedAfterRestart: true }, { forwardsBefore: 1, forwardsAfter: 0 }, "真实本机 OpenSSH 与 release 服务重启；未连接远端 Linux"), status: "PASS_LOCAL_CONTRACT" };
  } catch (error) { failure = error; }
  await cleanupResources(cleanups.reverse(), failure);
  return result;
}
