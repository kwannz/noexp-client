// A temporary OpenSSH server on 127.0.0.1 for UI tests, the Node counterpart of
// tests/support/local_sshd.rs: real /usr/sbin/sshd, real keys, a client config in a temporary
// HOME (never the user's ~/.ssh) and an initially empty known_hosts, so the first connection
// goes through the real host-key Ask.
import { execFileSync, spawn } from "node:child_process";
import { createWriteStream, existsSync } from "node:fs";
import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";

export const LOOPBACK_ALIAS = "noexp-loopback";

export function sshdAvailable() {
  return process.platform !== "win32" && existsSync("/usr/sbin/sshd");
}

export async function freePort() {
  const server = net.createServer();
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  await new Promise((resolve) => server.close(resolve));
  return port;
}

const accepts = (port) => new Promise((resolve) => {
  const socket = net.connect(port, "127.0.0.1");
  socket.once("connect", () => { socket.destroy(); resolve(true); });
  socket.once("error", () => resolve(false));
});

const keygen = (file) => execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-f", file]);

/** SHA256 fingerprint of a public key file, as `ssh-keygen -lf` prints it. */
export function fingerprintOf(publicKeyFile) {
  return execFileSync("ssh-keygen", ["-lf", publicKeyFile], { encoding: "utf8" }).split(" ")[1];
}

/**
 * Starts sshd in `dir` and writes `<home>/.ssh/config` with a `noexp-loopback` Host entry and
 * an `noexp-closed` entry pointing at a port nothing listens on (a real connection failure).
 */
export async function startLocalSshd(dir, home) {
  await mkdir(dir, { recursive: true });
  await mkdir(path.join(home, ".ssh"), { recursive: true });
  const hostKey = path.join(dir, "host_ed25519");
  const clientKey = path.join(dir, "client_ed25519");
  keygen(hostKey);
  keygen(clientKey);
  const authorized = path.join(dir, "authorized_keys");
  await copyFile(`${clientKey}.pub`, authorized);
  const port = await freePort();
  const closedPort = await freePort();
  const knownHosts = path.join(dir, "known_hosts");
  await writeFile(knownHosts, "");
  const serverConfig = path.join(dir, "sshd_config");
  await writeFile(serverConfig, [
    "ListenAddress 127.0.0.1", `Port ${port}`, `HostKey "${hostKey}"`, `PidFile "${path.join(dir, "sshd.pid")}"`,
    `AuthorizedKeysFile "${authorized}"`, "UsePAM no", "PasswordAuthentication no", "KbdInteractiveAuthentication no",
    "PubkeyAuthentication yes", "StrictModes no", "PermitUserRC no", "AllowAgentForwarding no", "AllowTcpForwarding local", "",
  ].join("\n"));
  const user = os.userInfo().username;
  const clientOptions = [
    `  User ${user}`, `  IdentityFile "${clientKey}"`, `  UserKnownHostsFile "${knownHosts}"`, "  GlobalKnownHostsFile /dev/null",
    "  IdentitiesOnly yes", "  IdentityAgent none", "  UpdateHostKeys no", "  StrictHostKeyChecking yes",
  ];
  await writeFile(path.join(home, ".ssh", "config"), [
    `Host ${LOOPBACK_ALIAS}`, "  HostName 127.0.0.1", `  Port ${port}`, ...clientOptions,
    "Host noexp-closed", "  HostName 127.0.0.1", `  Port ${closedPort}`, ...clientOptions, "",
  ].join("\n"));

  let child = null;
  const start = async () => {
    const log = createWriteStream(path.join(dir, "sshd.log"));
    child = spawn("/usr/sbin/sshd", ["-D", "-e", "-f", serverConfig], { stdio: ["ignore", "ignore", "pipe"] });
    child.stderr.pipe(log);
    const deadline = Date.now() + 5000;
    while (!(await accepts(port))) {
      if (child.exitCode !== null || Date.now() > deadline) {
        throw new Error(`temporary sshd failed to listen: ${await readFile(path.join(dir, "sshd.log"), "utf8")}`);
      }
      await delay(20);
    }
  };
  const stop = async () => {
    if (!child) return;
    const exited = new Promise((resolve) => child.once("exit", resolve));
    child.kill("SIGTERM");
    await exited;
    child = null;
  };
  await start();
  return {
    port,
    user,
    knownHosts,
    hostPublicKey: `${hostKey}.pub`,
    /** Replaces the host key and restarts sshd: the next connection sees a changed fingerprint. */
    async rotateHostKey() {
      await stop();
      await rm(hostKey);
      await rm(`${hostKey}.pub`);
      keygen(hostKey);
      await start();
    },
    stop,
  };
}
