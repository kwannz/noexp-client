// 职责：通过 React 官方开发工具接入点观察真实生产组件提交，不替换组件或状态源。
// 边界与依赖：脚本在页面加载前注入；仅采样 Fiber 已执行标志、帧间隔及长任务。
// 核心不变量：实际 App 和历史消息必须先被识别，缺失观测不能被算成零重渲染。
export const renderObserver = `(() => {
  const state = window.appEval = {
    renderer: null, root: null, armed: false, appType: null,
    appMounts: 0, historySeen: new Set(), appRenders: 0, historyRenders: 0,
    commits: 0, frames: [], longTasks: [],
  };
  const walk = (fiber, visit) => {
    if (!fiber) return;
    visit(fiber);
    for (let child = fiber.child; child; child = child.sibling) walk(child, visit);
  };
  window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
    supportsFiber: true,
    inject(renderer) { state.renderer = renderer; return 1; },
    onCommitFiberRoot(_id, root) {
      state.root = root;
      if (!state.appType) {
        const host = document.querySelector('#root > .h-dvh');
        if (host) walk(root.current, (fiber) => {
          if (fiber.stateNode !== host) return;
          let parent = fiber.return;
          while (parent && parent.tag !== 0 && parent.tag !== 15) parent = parent.return;
          if (parent) state.appType = parent.type;
        });
      }
      walk(root.current, (fiber) => {
        const executed = (fiber.flags & 1) !== 0;
        if (fiber.type === state.appType && state.appType && executed) {
          state.appMounts += 1;
          if (state.armed) state.appRenders += 1;
        }
        const id = fiber.memoizedProps?.msg?.id;
        if ((fiber.tag === 0 || fiber.tag === 15) && typeof id === 'string' && id.startsWith('app-eval-history-')) {
          state.historySeen.add(id);
          if (state.armed && executed) state.historyRenders += 1;
        }
      });
      if (state.armed) state.commits += 1;
    },
    onCommitFiberUnmount() {},
    onPostCommitFiberRoot() {},
    checkDCE() {},
  };
  new PerformanceObserver((list) => {
    if (state.armed) for (const task of list.getEntries()) state.longTasks.push({ start: task.startTime, duration: task.duration });
  }).observe({ type: 'longtask', buffered: false });
  let last;
  function frame(ts) {
    if (state.armed && last !== undefined) state.frames.push(ts - last);
    last = state.armed ? ts : undefined;
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
})()`;

export function mainThreadProfile(events) {
  const start = events.find((e) => e.name === "TimeStamp" && e.args?.data?.message === "app-eval-stream-start");
  const end = events.find((e) => e.name === "TimeStamp" && e.args?.data?.message === "app-eval-stream-end");
  if (!start || !end || end.ts <= start.ts) throw new Error("CDP stream measurement markers were not observed");
  const tasks = events.filter((e) => e.pid === start.pid && e.tid === start.tid && e.ph === "X" &&
    ["RunTask", "ThreadControllerImpl::RunTask"].includes(e.name) && e.dur > 0 && e.ts + e.dur > start.ts && e.ts < end.ts);
  if (!tasks.length) throw new Error("CDP did not record main-thread RunTask durations");
  // Union the top-level task intervals before binning, so nested tracing events are not double counted.
  const intervals = tasks.map((e) => [Math.max(e.ts, start.ts), Math.min(e.ts + e.dur, end.ts)]).sort((a, b) => a[0] - b[0]);
  const merged = [];
  for (const [a, b] of intervals) {
    const last = merged.at(-1);
    if (last && a <= last[1]) last[1] = Math.max(last[1], b);
    else merged.push([a, b]);
  }
  const frameUs = 1_000_000 / 60;
  const frames = Array.from({ length: Math.floor((end.ts - start.ts) / frameUs) }, () => 0);
  for (let i = 0; i < frames.length; i += 1) {
    const left = start.ts + i * frameUs, right = left + frameUs;
    for (const [a, b] of merged) frames[i] += Math.max(0, Math.min(b, right) - Math.max(a, left)) / 1000;
  }
  return { mainThreadWorkPer60HzFrameMs: frames, taskCount: tasks.length, measuredDurationMs: (end.ts - start.ts) / 1000 };
}
