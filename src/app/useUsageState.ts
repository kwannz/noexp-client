import { useEffect, useState } from "react";
import type { RunUsagePayload } from "@/core/bindings";
import { ipc } from "@/core/transport";

export function useUsageState(activeConvId: string | null) {
  const [usageByConv, setUsageByConv] = useState<
    Record<string, RunUsagePayload>
  >({});

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void ipc
      .listen("run:usage", (payload) => {
        if (cancelled) return;
        setUsageByConv((prev) => ({
          ...prev,
          [payload.conversationId]: payload,
        }));
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch((err) => {
        console.warn("[noexp/usage] failed to subscribe run:usage:", err);
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  return activeConvId ? (usageByConv[activeConvId] ?? null) : null;
}
