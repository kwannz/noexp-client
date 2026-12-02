import { useEffect, useState } from "react";
import { useI18n } from "@/core/i18n";
import { logError } from "@/core/log";
import { ipc } from "@/core/transport";

type LanState = "loading" | "loopback" | "lan" | "unknown";

/**
 * LAN-HARDEN-01: a standing notice shown while the Web shell runs in LAN mode, where anyone on
 * the network who opens the address gets a session without signing in (ADR-011). The state comes
 * from the server's own session report, never from the page URL, and the notice has no dismiss
 * control. When the report cannot be read the notice says so instead of assuming loopback.
 */
export function LanModeNotice() {
  const { t } = useI18n();
  const [state, setState] = useState<LanState>("loading");

  useEffect(() => {
    let alive = true;
    ipc.webShellLanMode().then(
      (lan) => { if (alive) setState(lan ? "lan" : "loopback"); },
      (err) => {
        logError("lan_notice", "read_lan_mode_failed", err);
        if (alive) setState("unknown");
      },
    );
    return () => { alive = false; };
  }, []);

  if (state === "loading" || state === "loopback") return null;
  return (
    <div
      role="status"
      data-testid="lan-mode-notice"
      className="bg-subtle px-4 py-2 text-xs text-ink-secondary"
    >
      {t(state === "lan" ? "lan.notice" : "lan.unknown")}
    </div>
  );
}
