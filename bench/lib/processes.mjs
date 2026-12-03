// The one process-table reader for bench scenarios that need to find (and kill) the processes a
// server started. A failure to read the table is the benchmark's own failure, so it is thrown as
// a HarnessError and never reported as "not observed".
import { spawnSync } from "node:child_process";
import { HarnessError } from "./scorecard.mjs";

const PS_MAX_BUFFER = 16 * 1024 * 1024;

function runPs(args) {
  const res = spawnSync("ps", args, { encoding: "utf8", maxBuffer: PS_MAX_BUFFER, env: { ...process.env, LC_ALL: "C" } });
  if (res.error) throw new HarnessError(`ps ${args.join(" ")} could not run: ${res.error.message}`);
  return res;
}

/** POSIX state and start identity for these PIDs only. Zombies have exited but are not reaped. */
export function processStates(pids) {
  if (!pids.length) return [];
  const args = ["-o", "pid=,ppid=,stat=,lstart=", "-p", [...new Set(pids)].join(",")];
  const res = runPs(args);
  // An empty selection exits 1 on both macOS and Linux. Other failures must not look like exit.
  if (res.status === 1 && !res.stdout.trim() && !res.stderr.trim()) return [];
  if (res.status !== 0 || res.stderr.trim()) throw new HarnessError(`ps process states exited ${res.status}: ${res.stderr.trim()}`);
  return res.stdout.split("\n").filter((line) => line.trim()).map((line) => {
    const match = /^\s*(\d+)\s+(\d+)\s+(\S+)\s+(.+?)\s*$/.exec(line);
    if (!match) throw new HarnessError("ps returned an invalid process state row");
    return { pid: Number(match[1]), ppid: Number(match[2]), state: match[3], startedAt: match[4] };
  });
}

function parse(stdout, withCommand) {
  const pattern = withCommand ? /^\s*(\d+)\s+(\d+)\s+(.*)$/ : /^\s*(\d+)\s+(\d+)\s*$/;
  return stdout.split("\n").map((line) => pattern.exec(line)).filter(Boolean)
    .map((m) => ({ pid: Number(m[1]), ppid: Number(m[2]), ...(withCommand ? { command: m[3] } : {}) }));
}

/**
 * Every live descendant of `rootPid` as `{ pid, ppid, command }`. The whole table is read as pid
 * and parent pid only; command lines are asked for the descendants alone, so other processes on
 * the machine with very long command lines cannot overflow the output buffer.
 */
export function descendantProcesses(rootPid) {
  const table = runPs(["-axo", "pid=,ppid="]);
  if (table.status !== 0) throw new HarnessError(`ps -axo pid=,ppid= exited ${table.status}: ${table.stderr.trim()}`);
  const all = parse(table.stdout, false);
  const pids = [];
  let frontier = [rootPid];
  while (frontier.length) {
    const next = all.filter((p) => frontier.includes(p.ppid)).map((p) => p.pid);
    pids.push(...next);
    frontier = next;
  }
  if (!pids.length) return [];
  const args = ["-o", "pid=,ppid=,command=", "-p", pids.join(",")];
  const res = runPs(args);
  // ps exits 1 when some of the listed processes have exited since the table was read.
  if (res.status !== 0 && res.status !== 1) throw new HarnessError(`ps ${args.join(" ")} exited ${res.status}: ${res.stderr.trim()}`);
  return parse(res.stdout, true);
}
