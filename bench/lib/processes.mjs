// The one process-table reader for bench scenarios that need to find (and kill) the processes a
// server started. A failure to read the table is the benchmark's own failure, so it is thrown as
// a HarnessError and never reported as "not observed".
import { spawnSync } from "node:child_process";
import { HarnessError } from "./scorecard.mjs";

const PS_MAX_BUFFER = 16 * 1024 * 1024;

function runPs(args) {
  const res = spawnSync("ps", args, { encoding: "utf8", maxBuffer: PS_MAX_BUFFER });
  if (res.error) throw new HarnessError(`ps ${args.join(" ")} could not run: ${res.error.message}`);
  return res;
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
