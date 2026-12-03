/**
 * CREAO-02: the composer's + menu. It attaches files from this device (the hidden file input the
 * composer owns) or text files from the folder bound to this chat, read through the same workspace
 * commands as the Files tool. Every attachment goes through the composer's single attach path, so
 * the count and size limits and the text check are the same wherever a file comes from.
 */
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { ArrowLeft, ArrowUp, FileText, Folder, FolderOpen, Loader2, Paperclip, Plus, Square, Wand2, X, Zap } from "lucide-react";
import type { Attachment, WorkspaceFileEntry } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Button, Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { MAX_ATTACHMENT_COUNT, MAX_TEXT_ATTACHMENT_BYTES, readWorkspaceAttachment, type FileLike } from "./attachments";

/** A workspace path chosen in the picker, sized like a file so the composer's limits apply to it. */
interface WorkspacePick extends FileLike {
  relPath: string;
}

interface ComposerActionsProps {
  conversationId: string | null;
  /** The folder bound to this chat (its worktree when it has one), or null when none is bound. */
  workspaceFolder: string | null;
  attachmentCount: number;
  onChooseLocal: () => void;
  /** Adds the picks through the composer's attach path: what was attached, and why the rest was not. */
  onAttachWorkspace: (picks: WorkspacePick[], read: (pick: WorkspacePick) => Promise<Attachment>) =>
    Promise<{ accepted: Attachment[]; errors: string[] }>;
  dismissSignal?: boolean;
}

const row = "flex w-full min-w-0 items-center gap-2 rounded-lg px-2.5 py-2 text-left text-xs text-ink-secondary hover:bg-subtle focus-visible:bg-subtle focus-visible:outline-none disabled:opacity-40 disabled:hover:bg-transparent";
const icon = "h-4 w-4 shrink-0 text-ink-muted";

function parentOf(dir: string): string {
  return dir.split("/").slice(0, -1).join("/");
}

export function ComposerActions({
  conversationId, workspaceFolder, attachmentCount, onChooseLocal, onAttachWorkspace, dismissSignal = false,
}: ComposerActionsProps) {
  const { t } = useI18n();
  const [view, setView] = useState<"menu" | "workspace" | null>(null);
  const [directory, setDirectory] = useState("");
  const [entries, setEntries] = useState<WorkspaceFileEntry[] | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const [chosen, setChosen] = useState<WorkspacePick[]>([]);
  const [typedPath, setTypedPath] = useState("");
  const [errors, setErrors] = useState<string[]>([]);
  const [reading, setReading] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const capacity = Math.max(0, MAX_ATTACHMENT_COUNT - attachmentCount);
  const bound = Boolean(conversationId && workspaceFolder);

  const close = (refocus = true) => {
    setView(null);
    if (refocus) trigger.current?.focus();
  };

  useEffect(() => {
    if (dismissSignal) setView(null);
  }, [dismissSignal]);

  useEffect(() => {
    if (!view) return;
    root.current?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    const outside = (event: MouseEvent) => {
      if (!root.current?.contains(event.target as Node)) setView(null);
    };
    // Escape closes the menu wherever focus is (a removed chip leaves it on the page body).
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setView(null);
      trigger.current?.focus();
    };
    document.addEventListener("mousedown", outside);
    window.addEventListener("keydown", escape, true);
    return () => {
      document.removeEventListener("mousedown", outside);
      window.removeEventListener("keydown", escape, true);
    };
  }, [view]);

  useEffect(() => {
    if (view !== "workspace" || !conversationId || !workspaceFolder) return;
    let current = true;
    setEntries(null);
    setListError(null);
    ipc.listWorkspaceEntries(conversationId, directory || null).then((items) => {
      if (current) setEntries(items);
    }, (reason: unknown) => {
      logWarn("composer", "list_workspace_entries failed", reason);
      if (!current) return;
      setEntries([]);
      setListError(describeAppError(reason, t).summary);
    });
    return () => { current = false; };
  }, [view, directory, conversationId, workspaceFolder, t]);

  const openWorkspace = () => {
    setDirectory("");
    setChosen([]);
    setTypedPath("");
    setErrors([]);
    setView("workspace");
  };

  const toggle = (pick: WorkspacePick) => {
    setErrors([]);
    setChosen((prev) => prev.some((p) => p.relPath === pick.relPath)
      ? prev.filter((p) => p.relPath !== pick.relPath)
      : prev.length < capacity ? [...prev, pick] : prev);
  };

  const addTypedPath = (event: FormEvent) => {
    event.preventDefault();
    const relPath = typedPath.trim().replace(/^\.\/+/, "");
    if (!relPath || chosen.some((p) => p.relPath === relPath) || chosen.length >= capacity) return;
    // Its size is known only once it is read; the server and the text check enforce the limit.
    setChosen([...chosen, { relPath, name: relPath, type: "text/plain", size: 0 }]);
    setTypedPath("");
  };

  const attach = async () => {
    if (!conversationId || reading || chosen.length === 0) return;
    setReading(true);
    setErrors([]);
    const read = (pick: WorkspacePick) => readWorkspaceAttachment(conversationId, pick.relPath, t);
    try {
      const { accepted, errors: refused } = await onAttachWorkspace(chosen, read);
      // What was not attached stays chosen, so the user can fix or remove it.
      setChosen(chosen.filter((p) => !accepted.some((a) => a.name === p.relPath)));
      setErrors(refused);
      if (refused.length === 0) close();
    } finally {
      setReading(false);
    }
  };

  const keydown = (event: KeyboardEvent) => {
    if (view !== "menu" || !["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const items = Array.from(root.current?.querySelectorAll<HTMLButtonElement>("[role=menuitem]:not(:disabled)") ?? []);
    if (!items.length) return;
    event.preventDefault();
    const index = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1
      : (index + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    items[next].focus();
  };

  const isChosen = (relPath: string) => chosen.some((p) => p.relPath === relPath);
  const openBelow =
    typeof window !== "undefined" &&
    trigger.current !== null &&
    trigger.current.getBoundingClientRect().top < window.innerHeight * 0.45;

  return (
    <div ref={root} className="relative" onKeyDown={keydown}>
      <Tooltip label={t("composer.attachTooltip")} side="top" align="start">
        <Button ref={trigger} type="button" variant="ghost" size="icon" className="h-7 w-7 rounded-full text-ink-secondary hover:text-ink-primary"
          aria-label={t("composer.attachAria")} aria-haspopup="menu" aria-expanded={view !== null}
          onClick={() => (view ? close(false) : setView("menu"))}>
          <Plus className="h-4 w-4" strokeWidth={1.7} />
        </Button>
      </Tooltip>
      {view && (
        <div className={cn(
          "fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:left-0 sm:z-40 sm:w-80 max-w-[calc(100vw-24px)] max-h-[60vh] overflow-auto rounded-xl border border-hairline bg-surface p-1.5 shadow-popover",
          openBelow ? "sm:bottom-auto sm:top-9" : "sm:top-auto sm:bottom-9",
        )}>
          {view === "menu" ? (
            <div role="menu" aria-label={t("composer.attachAria")}>
              <button data-autofocus type="button" role="menuitem" className={row}
                onClick={() => { close(false); onChooseLocal(); }}>
                <Paperclip className={icon} />{t("composer.files.local")}
              </button>
              <button type="button" role="menuitem" className={row} onClick={openWorkspace}>
                <FolderOpen className={icon} />{t("composer.files.workspace")}
              </button>
            </div>
          ) : (
            <section role="dialog" aria-label={t("composer.files.workspace")} aria-busy={reading} className="space-y-2 p-1">
              <div className="flex items-center gap-2">
                <FolderOpen className={icon} />
                <strong className="flex-1 text-xs font-semibold text-ink-primary">{t("composer.files.workspace")}</strong>
                <button data-autofocus type="button" onClick={() => close()} aria-label={t("common.close")}
                  className="rounded p-0.5 text-ink-muted hover:text-ink-primary">
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
              {!bound ? <p role="status" className="px-1 text-xs text-ink-muted">{t("composer.files.unbound")}</p> : <>
                <div className="flex items-center gap-1.5 rounded-md bg-subtle px-1.5 py-1 text-xs">
                  <button type="button" disabled={!directory || reading} aria-label={t("composer.files.up")}
                    className="rounded p-0.5 text-ink-secondary disabled:opacity-35" onClick={() => setDirectory(parentOf(directory))}>
                    <ArrowLeft className="h-3.5 w-3.5" />
                  </button>
                  <span className="truncate font-mono text-ink-secondary" title={workspaceFolder ?? undefined}>
                    {directory || workspaceFolder}
                  </span>
                </div>
                <div className="max-h-44 overflow-auto">
                  {entries === null ? <p role="status" className={row}>{t("common.loading")}</p>
                    : listError ? <p role="alert" className="px-2.5 py-2 text-xs text-accent-rose">{listError}</p>
                    : entries.length === 0 ? <p role="status" className={row}>{t("composer.files.empty")}</p>
                    : entries.map((entry) => entry.isDir ? (
                      <button type="button" key={entry.relPath} className={row} disabled={reading}
                        onClick={() => setDirectory(entry.relPath)}>
                        <Folder className={icon} /><span className="truncate">{entry.name}</span>
                      </button>
                    ) : (
                      <label key={entry.relPath} className={cn(row, entry.sizeBytes > MAX_TEXT_ATTACHMENT_BYTES && "opacity-40")}>
                        <input type="checkbox" checked={isChosen(entry.relPath)}
                          disabled={reading || entry.sizeBytes > MAX_TEXT_ATTACHMENT_BYTES || (!isChosen(entry.relPath) && chosen.length >= capacity)}
                          onChange={() => toggle({ relPath: entry.relPath, name: entry.relPath, type: "text/plain", size: entry.sizeBytes })} />
                        <FileText className={icon} />
                        <span className="min-w-0 flex-1 truncate">{entry.name}</span>
                        {entry.sizeBytes > MAX_TEXT_ATTACHMENT_BYTES && <span className="shrink-0 text-ink-muted">{t("composer.files.tooLarge")}</span>}
                      </label>
                    ))}
                </div>
                <form onSubmit={addTypedPath} className="flex items-center gap-1 border-t border-hairline pt-2">
                  <input value={typedPath} onChange={(e) => setTypedPath(e.target.value)} disabled={reading}
                    aria-label={t("composer.files.path")} placeholder={t("composer.files.path")}
                    className="min-w-0 flex-1 rounded border border-hairline bg-canvas px-2 py-1 text-xs text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong" />
                  <button type="submit" aria-label={t("composer.files.addPath")}
                    disabled={reading || !typedPath.trim() || chosen.length >= capacity}
                    className="rounded p-1 text-ink-secondary hover:text-ink-primary disabled:opacity-40">
                    <Plus className="h-3.5 w-3.5" />
                  </button>
                </form>
                {chosen.length > 0 && (
                  <div className="flex flex-wrap gap-1">
                    {chosen.map((pick) => (
                      <button type="button" key={pick.relPath} disabled={reading} title={pick.relPath} onClick={() => toggle(pick)}
                        aria-label={t("composer.files.remove", { name: pick.relPath })}
                        className="flex max-w-full items-center gap-1 rounded bg-subtle px-1.5 py-0.5 text-xs text-ink-secondary">
                        <span className="truncate font-mono">{pick.relPath}</span><X className="h-3 w-3 shrink-0" />
                      </button>
                    ))}
                  </div>
                )}
                <p className="px-1 text-xs text-ink-muted">{t("composer.files.limit", { count: MAX_ATTACHMENT_COUNT })}</p>
                {errors.length > 0 && <p role="alert" className="break-words px-1 text-xs text-accent-rose">{errors.join(" ")}</p>}
                <button type="button" onClick={() => void attach()} disabled={reading || chosen.length === 0}
                  className="w-full rounded-md bg-primary px-2 py-1.5 text-xs font-medium text-primary-ink hover:opacity-90 disabled:opacity-40">
                  {reading ? t("common.loading") : t("composer.files.attach", { count: chosen.length })}
                </button>
              </>}
            </section>
          )}
        </div>
      )}
    </div>
  );
}

interface ComposerSubmitControlsProps {
  hasText: boolean;
  hasAttachments: boolean;
  isStreaming: boolean;
  isEnhancing: boolean;
  gatewayConfigured: boolean;
  usageSlot?: ReactNode;
  onEnhancePrompt: () => void;
  onSend: () => void;
  onQueueSend?: () => void;
  onInjectNow?: () => void;
  onCancel: () => void;
}

/**
 * Right-side Composer footer controls: usage meter, prompt enhancement, and
 * compact send / streaming controls (joined Queue + quick Interrupt pill beside Stop).
 */
export function ComposerSubmitControls({
  hasText,
  hasAttachments,
  isStreaming,
  isEnhancing,
  gatewayConfigured,
  usageSlot,
  onEnhancePrompt,
  onSend,
  onQueueSend,
  onInjectNow,
  onCancel,
}: ComposerSubmitControlsProps) {
  const { t } = useI18n();
  const canQueue = Boolean((hasText || hasAttachments) && onQueueSend);
  const canInject = Boolean(hasText && onInjectNow);

  return (
    <div
      data-testid="composer-submit-controls"
      className="ml-auto flex shrink-0 items-center justify-end gap-1"
    >
      {usageSlot}
      {!isStreaming && (
        <Tooltip label={t("composer.enhanceTooltip")} side="top" align="end">
          <button
            type="button"
            disabled={!hasText || isEnhancing}
            onClick={onEnhancePrompt}
            aria-label={t("composer.enhance")}
            className={cn(
              "inline-flex items-center justify-center h-7 w-7 rounded-lg hover:bg-subtle text-ink-secondary hover:text-ink-primary disabled:opacity-35 duration-fast active:scale-[0.96] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
              PRESS_TRANSITION,
            )}
          >
            {isEnhancing ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-warm" />
            ) : (
              <Wand2 className="h-3.5 w-3.5" strokeWidth={1.65} />
            )}
          </button>
        </Tooltip>
      )}

      {isStreaming ? (
        <div className="flex items-center gap-1">
          {(canQueue || canInject) && (
            <div
              data-testid="composer-streaming-send-group"
              className="inline-flex h-7 items-center rounded-full bg-primary text-primary-ink"
            >
              {canQueue && onQueueSend && (
                <Tooltip label={t("queue.enqueueTooltip")} side="top" align="end">
                  <button
                    type="button"
                    onClick={onQueueSend}
                    className={cn(
                      "inline-flex items-center justify-center h-7 w-7 rounded-l-full hover:opacity-90 duration-fast active:scale-[0.95] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                      !canInject && "rounded-r-full",
                      PRESS_TRANSITION,
                    )}
                    aria-label={t("queue.enqueueAria")}
                  >
                    <ArrowUp className="h-3.5 w-3.5 stroke-[2.2]" />
                  </button>
                </Tooltip>
              )}
              {canQueue && canInject && (
                <span aria-hidden="true" className="h-3.5 w-px bg-primary-ink/25" />
              )}
              {canInject && onInjectNow && (
                <Tooltip label={t("queue.injectNowTooltip")} side="top" align="end">
                  <button
                    type="button"
                    onClick={onInjectNow}
                    className={cn(
                      "inline-flex items-center justify-center h-7 w-7 rounded-r-full hover:opacity-90 duration-fast active:scale-[0.95] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
                      !canQueue && "rounded-l-full",
                      PRESS_TRANSITION,
                    )}
                    aria-label={t("queue.injectNow")}
                  >
                    <Zap className="h-3.5 w-3.5" />
                  </button>
                </Tooltip>
              )}
            </div>
          )}
          <button
            key="stop-btn"
            type="button"
            onClick={onCancel}
            className={cn(
              "inline-flex items-center justify-center h-7 w-7 rounded-full bg-[var(--accent-rose-soft)] border border-accent-rose/45 text-accent-rose hover:opacity-90 duration-fast active:scale-[0.95] animate-icon-morph",
              PRESS_TRANSITION,
            )}
            aria-label={t("composer.stopResponseAria")}
          >
            <Square className="h-3 w-3 fill-current" />
          </button>
        </div>
      ) : (
        <button
          key="send-btn"
          type="button"
          disabled={!hasText && !hasAttachments}
          onClick={onSend}
          title={gatewayConfigured ? t("composer.sendMessageAria") : t("chat.gatewayRequiredSend")}
          className={cn(
            "inline-flex items-center justify-center h-7 w-7 rounded-full hover:opacity-90 disabled:hover:opacity-100 disabled:bg-subtle disabled:text-ink-muted disabled:border disabled:border-hairline duration-fast active:scale-[0.95] animate-icon-morph",
            "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            PRESS_TRANSITION,
            gatewayConfigured
              ? "bg-primary text-primary-ink"
              : "bg-subtle text-ink-secondary border border-hairline",
          )}
          aria-label={t("composer.sendMessageAria")}
        >
          <ArrowUp className="h-4 w-4 stroke-[2.2]" />
        </button>
      )}
    </div>
  );
}
