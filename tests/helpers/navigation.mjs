// 职责：等待显式页面导航实际加载新文档，再读取新页面。
// 边界与依赖：只用于真实 Chromium 验收，通过现有 CDP page 接口观察导航。
// 核心不变量：命令收到确认不等于新文档已加载；导航失败继续向调用者报告。
export async function waitForDocument(page, action) {
  await page.call("Page.enable");
  await page.call("Page.setLifecycleEventsEnabled", { enabled: true });
  const { frameTree } = await page.call("Page.getFrameTree");
  const previous = frameTree.frame;
  let timer;
  let unsubscribe;
  const loaded = new Promise((resolve, reject) => {
    timer = setTimeout(() => reject(new Error("The new document did not finish loading")), 15000);
    unsubscribe = page.on("Page.lifecycleEvent", (event) => {
      if (event.frameId === previous.id && event.loaderId !== previous.loaderId && event.name === "load") resolve();
    });
  });
  try {
    const [result] = await Promise.all([Promise.resolve().then(action), loaded]);
    return result;
  } finally {
    clearTimeout(timer);
    unsubscribe();
  }
}
