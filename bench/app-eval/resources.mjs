// 职责：记录验收命令创建的真实子进程身份，并在结束后检查残留。
// 边界与依赖：复用唯一进程表读取器，只跟踪当前验收进程的后代。
// 核心不变量：PID 与启动时间共同匹配；其他会话的进程不进入清理或残留统计。
import assert from "node:assert/strict";
import { descendantProcesses, processStates } from "../lib/processes.mjs";
import { setTimeout as delay } from "node:timers/promises";

export function observeResources() {
  const observed = new Map();
  let failure;
  const sample = () => {
    try {
      const children = descendantProcesses(process.pid);
      for (const item of processStates(children.map((child) => child.pid))) observed.set(`${item.pid}:${item.startedAt}`, item);
    } catch (error) { failure = error; }
  };
  sample();
  const timer = setInterval(sample, 500);
  return async () => {
    clearInterval(timer);
    sample();
    if (failure) throw failure;
    let remaining = [];
    const deadline = Date.now() + 5000;
    do {
      remaining = processStates([...observed.values()].map((item) => item.pid)).filter((item) => observed.has(`${item.pid}:${item.startedAt}`));
      if (!remaining.length) break;
      await delay(100);
    } while (Date.now() < deadline);
    assert.deepEqual(remaining, [], "owned processes must exit; no orphan process is accepted");
    return { sampledIdentities: observed.size, remaining, intervalMs: 500, boundary: "只计当前验收拥有的进程；短于采样周期的进程由各驱动清理回归补充守护" };
  };
}
