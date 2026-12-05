/**
 * 职责：连接真实 PTY 会话与终端模拟器，呈现输入、尺寸与后台保留控制。
 * 边界与依赖：仅依赖本功能状态、共享 IPC 与 UI；审批由后端统一处理。
 * 核心不变量：输入按确认保序，失败阻止后续字节；未保留会话离开即取消，远端不可操作本机终端。
 */
import { useEffect, useRef, useState } from "react";
import type { IDisposable, Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { TerminalSessionInfo } from "@/core/bindings";
import { ipc, isTauriRuntime } from "@/core/transport";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { generateTerminalExecId, useTerminalStore } from "./store";

export function InteractiveTerminal({ conversationId, cwd, className, onClose }: {
  conversationId: string | null; cwd: string | null; className?: string; onClose: () => void;
}) {
  const { t } = useI18n();
  const [command, setCommand] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [sessions, setSessions] = useState<TerminalSessionInfo[]>([]);
  const [error, setError] = useState<unknown>(null);
  const [lan, setLan] = useState(false);
  const [detaching, setDetaching] = useState(false);
  const [ready, setReady] = useState(0);
  const container = useRef<HTMLDivElement>(null);
  const emulator = useRef<Terminal | null>(null);
  const ownership = useRef(new Map<string, boolean>());
  const inputQueues = useRef(new Map<string, Promise<void>>());
  const rendered = useRef({ id: "", output: "" });
  const entries = useTerminalStore((state) => state.entries);
  const runCommand = useTerminalStore((state) => state.runCommand);
  const remote = !isTauriRuntime() && !["localhost", "127.0.0.1", "[::1]"].includes(window.location.hostname);
  const active = sessions.find((session) => session.execId === selected);
  const entry = entries.find((item) => item.execId === selected);
  const accepting = entry ? entry.status === "running" && entry.manualControl !== "cancelling" : Boolean(active);
  const running = accepting || Boolean(entry?.manualControl);
  const resizable = accepting && Boolean(active);
  const inputState = useRef({ selected, accepting, resizable, remote });
  inputState.current = { selected, accepting, resizable, remote };

  useEffect(() => {
    let disposed = false;
    void ipc.webShellLanMode().then(setLan).catch(setError);
    const refresh = async () => {
      if (remote) return;
      try {
        const current = await ipc.listTerminalSessions();
        if (!disposed) setSessions(current.filter((session) => session.conversationId === conversationId));
      } catch (failure) { if (!disposed) setError(failure); }
    };
    void refresh();
    const timer = window.setInterval(() => void refresh(), 500);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      for (const [id, detached] of ownership.current) {
        if (!detached) void ipc.cancelTerminalCommand(id).catch(setError);
      }
    };
  }, [conversationId, remote]);

  useEffect(() => {
    const element = container.current;
    if (!element) return;
    let disposed = false;
    let observer: ResizeObserver | undefined;
    let fitFrame = 0;
    let terminal: Terminal | undefined;
    let input: IDisposable | undefined;
    let resize: IDisposable | undefined;
    void (async () => {
      const [Xterm, XtermFit] = await Promise.all([import("@xterm/xterm"), import("@xterm/addon-fit")]);
      if (disposed) return;
      const current = new Xterm.Terminal({ fontSize: 13, cursorBlink: true, scrollback: 3000, theme: { background: "#18181b", foreground: "#e4e4e7" } });
      terminal = current;
      const fit = new XtermFit.FitAddon();
      current.loadAddon(fit);
      current.open(element);
      current.textarea?.setAttribute("aria-label", t("terminal.inputLabel"));
      emulator.current = current;
      rendered.current = { id: "", output: "" };
      observer = new ResizeObserver(() => {
        cancelAnimationFrame(fitFrame);
        fitFrame = requestAnimationFrame(() => {
          if (element.clientWidth > 0 && element.clientHeight > 0) fit.fit();
        });
      });
      observer.observe(element);
      input = current.onData((value) => {
        const state = inputState.current;
        if (!state.selected || !state.accepting || state.remote) return;
        const id = state.selected;
        const next = (inputQueues.current.get(id) ?? Promise.resolve()).then(async () => {
          await ipc.writeTerminal(id, value);
        });
        inputQueues.current.set(id, next);
        void next.then(() => {
          if (inputQueues.current.get(id) === next) inputQueues.current.delete(id);
        }, setError);
      });
      resize = current.onResize((size) => {
        const state = inputState.current;
        if (state.selected && state.resizable) void ipc.resizeTerminal(state.selected, size).catch(setError);
      });
      fit.fit();
      setReady((value) => value + 1);
    })().catch((failure: unknown) => { if (!disposed) setError(failure); });
    return () => { disposed = true; cancelAnimationFrame(fitFrame); observer?.disconnect(); input?.dispose(); resize?.dispose(); terminal?.dispose(); emulator.current = null; };
  }, [t]);

  useEffect(() => {
    const terminal = emulator.current;
    if (terminal && selected && resizable) void ipc.resizeTerminal(selected, { rows: terminal.rows, cols: terminal.cols }).catch(setError);
  }, [selected, resizable, ready]);

  useEffect(() => {
    const terminal = emulator.current;
    if (!terminal) return;
    const output = entry?.stdout ?? "";
    if (rendered.current.id !== selected || !output.startsWith(rendered.current.output)) {
      terminal.reset();
      terminal.write(output);
    } else terminal.write(output.slice(rendered.current.output.length));
    rendered.current = { id: selected ?? "", output };
  }, [entry?.stdout, selected, accepting, ready]);

  const start = () => {
    if (!command.trim() || remote || running) return;
    const id = generateTerminalExecId();
    ownership.current.set(id, false);
    setSelected(id);
    setError(null);
    void runCommand({ execId: id, conversationId, cwd, command, size: { rows: emulator.current?.rows ?? 24, cols: emulator.current?.cols ?? 80 } });
  };
  const detach = async () => {
    if (!selected) return;
    setDetaching(true);
    try {
      const result = await ipc.detachTerminal(selected);
      ownership.current.set(selected, result.detached);
      useTerminalStore.setState((state) => ({ entries: state.entries.map((item) => item.execId === selected ? { ...item, manualControl: undefined } : item) }));
      setSessions((current) => current.map((item) => item.execId === selected ? result : item));
    } catch (failure) { setError(failure); }
    finally { setDetaching(false); }
  };

  return <section className={cn("flex h-full min-h-0 flex-col", className)} data-testid="interactive-terminal">
    <header className="flex flex-wrap items-center gap-2 border-b border-hairline p-2">
      <span className="flex-1 text-sm">{t("terminal.interactive")}</span>
      <Button size="xs" variant="ghost" onClick={onClose}>{t("terminal.commandView")}</Button>
      {active && accepting && <>
        <Button size="xs" disabled={active.detached || detaching} onClick={() => void detach()}>{t(active.detached ? "terminal.detached" : "terminal.detach")}</Button>
        <Button size="xs" onClick={() => void ipc.signalTerminal(active.execId, "stop").catch(setError)}>{t("common.stop")}</Button>
        <Button size="xs" variant="danger" onClick={() => void ipc.signalTerminal(active.execId, "kill").catch(setError)}>{t("terminal.kill")}</Button>
      </>}
    </header>
    {(lan || remote) && <p role="note" className="border-b border-hairline p-2 text-xs text-ink-secondary">{t("terminal.lanNotice")}</p>}
    {sessions.length > 0 && <select className="bg-surface p-2 text-xs" aria-label={t("terminal.sessionLabel")} value={selected ?? ""} onChange={(event) => setSelected(event.target.value)}>
      <option value="">{t("terminal.sessionLabel")}</option>
      {sessions.map((session) => <option key={session.execId} value={session.execId}>{session.command}{session.detached ? ` · ${t("terminal.detached")}` : ""}</option>)}
    </select>}
    {(error != null || entry?.failure != null) && <p role="alert" className="p-2 text-xs text-accent-rose">{describeErrorSummary(error ?? entry?.failure, t)}</p>}
    {!selected && <p className="p-2 text-xs text-ink-muted">{t("terminal.interactiveEmpty")}</p>}
    <div ref={container} className="min-h-[160px] flex-1 overflow-hidden bg-[#18181b] p-2" />
    {entry?.exitCode != null && <p className="px-2 text-xs">{t("terminal.exitCode", { code: entry.exitCode })}</p>}
    <form className="flex gap-2 border-t border-hairline p-2" onSubmit={(event) => { event.preventDefault(); start(); }}>
      <input data-testid="interactive-command-input" className="min-w-0 flex-1 bg-transparent font-mono text-sm" value={command} onChange={(event) => setCommand(event.target.value)} placeholder={t("terminal.commandPlaceholder")} aria-label={t("terminal.commandPlaceholder")} readOnly={running} disabled={remote} />
      <Button type="submit" size="sm" disabled={remote || running || !command.trim()}>{t("terminal.runButton")}</Button>
      {running && !active && <Button type="button" size="sm" onClick={() => { if (selected) void ipc.cancelTerminalCommand(selected).catch(setError); }}>{t("common.stop")}</Button>}
    </form>
  </section>;
}
