/**
 * 职责：将注册表里的实体管理页面连接到 /apps、/integrations 和 /skills。
 * 边界与依赖：仅在应用组装层组合各 feature；URL 与布局状态共享一个切换入口。
 * 核心不变量：前进/后退和直接地址可恢复页面，切换页面不销毁管理表单状态。
 */
import { useEffect, useRef } from "react";
import { useLayoutStore } from "@/core/layoutStore";
import { ENTITY_TOOLS } from "./toolRegistry";

export function useEntityNavigation(sessionReady: boolean) {
  const active = useLayoutStore((state) => state.activePage);
  const readyRef = useRef(false);
  if (sessionReady) readyRef.current = true;
  const ready = readyRef.current;
  useEffect(() => {
    if (!ready) return;
    let navigatingHistory = false;
    const fromUrl = () => {
      navigatingHistory = true;
      const tool = ENTITY_TOOLS.find((entry) => entry.pagePath === window.location.pathname);
      if (tool) {
        tool.onEntry?.();
        useLayoutStore.getState().setActivePage(tool.id);
      } else if (ENTITY_TOOLS.some((entry) => entry.id === useLayoutStore.getState().activePage))
        useLayoutStore.getState().setActivePage(null);
      navigatingHistory = false;
    };
    fromUrl();
    window.addEventListener("popstate", fromUrl);
    const unsubscribe = useLayoutStore.subscribe((next, previous) => {
      if (navigatingHistory || next.activePage === previous.activePage) return;
      const route = ENTITY_TOOLS.find((entry) => entry.id === next.activePage)?.pagePath;
      const leftPage = ENTITY_TOOLS.some((entry) => entry.id === previous.activePage);
      if (route && window.location.pathname !== route) window.history.pushState(null, "", route);
      else if (!route && leftPage) window.history.pushState(null, "", "/");
    });
    return () => {
      unsubscribe();
      window.removeEventListener("popstate", fromUrl);
    };
  }, [ready]);
  return ENTITY_TOOLS.some((tool) => tool.id === active);
}

export function EntityPages() {
  const active = useLayoutStore((state) => state.activePage);
  return (
    <>
      {ENTITY_TOOLS.map(({ id, component: Tool }) => (
        <Tool key={id} open={active === id} onClose={() => useLayoutStore.getState().setActivePage(null)} />
      ))}
    </>
  );
}
