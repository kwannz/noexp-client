import { useCallback, useEffect, useRef, useState } from "react";
import {
  Brain,
  Check,
  Database,
  Download,
  Loader2,
  Pencil,
  Plus,
  RefreshCw,
  Save,
  Search,
  Star,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import type {
  MemoryBackendKind,
  MemoryEntry,
  MemorySource,
  PalaceConfig,
} from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { buildExportFilename, triggerTextDownload } from "@/ui/download";
import { cn, extractErrorMessage } from "@/ui/utils";
import { Badge, Button, Drawer, Switch } from "@/ui/primitives";
import {
  buildPalaceExportJson,
  createEmptyPalaceDraft,
  parsePalaceImportJson,
  validatePalaceDraft,
} from "@/features/memory/memoryLogic";
import { useMemoryStore } from "@/features/memory/store";

interface MemoryPalaceDrawerProps {
  open: boolean;
  onClose: () => void;
  conversationId: string | null;
  onNotice?: (text: string, kind?: "info" | "error") => void;
}

const SOURCE_KEYS: Record<MemorySource, TranslationKey> = {
  auto_distill: "memory.source.auto_distill",
  explicit_user: "memory.source.explicit_user",
  explicit_model: "memory.source.explicit_model",
  tool_artifact: "memory.source.tool_artifact",
};

export function MemoryPalaceDrawer({
  open,
  onClose,
  conversationId,
  onNotice,
}: MemoryPalaceDrawerProps) {
  const { t } = useI18n();

  const palaces = useMemoryStore((s) => s.palaces);
  const activePalaceId = useMemoryStore((s) => s.activePalaceId);
  const mountedByConversation = useMemoryStore((s) => s.mountedByConversation);
  const entries = useMemoryStore((s) => s.entries);
  const setPalaces = useMemoryStore((s) => s.setPalaces);
  const setActivePalaceId = useMemoryStore((s) => s.setActivePalaceId);
  const setMountedForConversation = useMemoryStore(
    (s) => s.setMountedForConversation,
  );
  const toggleMountForConversation = useMemoryStore(
    (s) => s.toggleMountForConversation,
  );
  const setWritableForConversation = useMemoryStore(
    (s) => s.setWritableForConversation,
  );
  const setEntries = useMemoryStore((s) => s.setEntries);
  const removeEntry = useMemoryStore((s) => s.removeEntry);

  const selectedPalace =
    palaces.find((p) => p.id === activePalaceId) ?? palaces[0] ?? null;
  const mountedIds = conversationId
    ? (mountedByConversation[conversationId] ?? [])
    : [];

  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<PalaceConfig | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [loadingEntries, setLoadingEntries] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [roomFilter, setRoomFilter] = useState("");
  const [newContent, setNewContent] = useState("");
  const [newRoom, setNewRoom] = useState("general");
  const [statusBanner, setStatusBanner] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const importInputRef = useRef<HTMLInputElement>(null);

  const notify = useCallback(
    (text: string, kind: "info" | "error" = "info") => {
      setStatusBanner(text);
      onNotice?.(text, kind);
    },
    [onNotice],
  );

  const refreshPalaces = useCallback(async () => {
    try {
      const list = await ipc.listPalaces();
      setPalaces(list);
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    }
  }, [notify, setPalaces]);

  const refreshEntries = useCallback(
    async (palaceId: string) => {
      setLoadingEntries(true);
      try {
        const list = await ipc.listMemories({
          palaceId,
          room: roomFilter.trim() || null,
          query: searchQuery.trim() || null,
          limit: 200,
        });
        setEntries(list);
      } catch (err) {
        notify(extractErrorMessage(err), "error");
      } finally {
        setLoadingEntries(false);
      }
    },
    [notify, roomFilter, searchQuery, setEntries],
  );

  useEffect(() => {
    if (!open) return;
    void refreshPalaces();
    if (!conversationId) return;
    let cancelled = false;
    void ipc
      .listMountedPalaces(conversationId)
      .then((mounts) => {
        if (!cancelled) {
          setMountedForConversation(
            conversationId,
            mounts.map((m) => m.palaceId),
          );
        }
      })
      .catch((err) => {
        if (!cancelled) notify(extractErrorMessage(err), "error");
      });
    return () => {
      cancelled = true;
    };
  }, [open, conversationId, refreshPalaces, setMountedForConversation, notify]);

  useEffect(() => {
    if (!open || !selectedPalace) {
      if (!selectedPalace) setEntries([]);
      return;
    }
    const timer = window.setTimeout(() => {
      void refreshEntries(selectedPalace.id);
    }, 120);
    return () => window.clearTimeout(timer);
  }, [open, selectedPalace, searchQuery, roomFilter, refreshEntries, setEntries]);

  const startCreate = () => {
    setDraft(createEmptyPalaceDraft());
    setFormError(null);
    setEditing(true);
  };

  const startEdit = (palace: PalaceConfig) => {
    setDraft({
      ...palace,
      externalApiKey: "",
    });
    setFormError(null);
    setEditing(true);
  };

  const handleSavePalace = async () => {
    if (!draft) return;
    const validationErr = validatePalaceDraft(draft);
    if (validationErr) {
      setFormError(validationErr);
      return;
    }
    setBusy(true);
    setFormError(null);
    try {
      const cleanKey = draft.externalApiKey?.trim();
      const payload: PalaceConfig = {
        ...draft,
        name: draft.name.trim(),
        externalUrl:
          draft.backend === "qdrant"
            ? draft.externalUrl?.trim() || null
            : null,
        externalApiKey:
          draft.backend === "qdrant" && cleanKey ? cleanKey : null,
        embeddingModel: draft.embeddingModel.trim() || "text-embedding-3-small",
      };
      const saved = await ipc.savePalace(payload);
      await refreshPalaces();
      setActivePalaceId(saved.id);
      setEditing(false);
    } catch (err) {
      setFormError(extractErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeletePalace = async (palaceId: string) => {
    setBusy(true);
    try {
      await ipc.deletePalace(palaceId);
      setConfirmDeleteId(null);
      if (conversationId && mountedIds.includes(palaceId)) {
        const nextIds = mountedIds.filter((id) => id !== palaceId);
        setMountedForConversation(conversationId, nextIds);
        await ipc.mountPalaces({ conversationId, palaceIds: nextIds });
      }
      await refreshPalaces();
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const persistMounts = async (nextIds: string[]) => {
    if (!conversationId) return;
    try {
      const saved = await ipc.mountPalaces({
        conversationId,
        palaceIds: nextIds,
      });
      setMountedForConversation(
        conversationId,
        saved.map((m) => m.palaceId),
      );
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    }
  };

  const handleToggleMount = async (palaceId: string) => {
    if (!conversationId) return;
    const nextIds = toggleMountForConversation(conversationId, palaceId);
    await persistMounts(nextIds);
  };

  const handleSetWritable = async (palaceId: string) => {
    if (!conversationId) return;
    const nextIds = setWritableForConversation(conversationId, palaceId);
    await persistMounts(nextIds);
  };

  const handleRememberManual = async () => {
    if (!selectedPalace || !newContent.trim() || busy) return;
    setBusy(true);
    try {
      await ipc.rememberEntry({
        palaceId: selectedPalace.id,
        room: newRoom.trim() || "general",
        content: newContent.trim(),
        conversationId,
        source: "explicit_user",
      });
      setNewContent("");
      await refreshEntries(selectedPalace.id);
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteEntry = async (entry: MemoryEntry) => {
    try {
      await ipc.deleteMemory({
        palaceId: entry.palaceId,
        entryId: entry.id,
      });
      removeEntry(entry.id);
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    }
  };

  const handleExport = async () => {
    if (!selectedPalace) return;
    setBusy(true);
    try {
      const exported = await ipc.exportPalace(selectedPalace.id);
      const json = buildPalaceExportJson(selectedPalace.name, exported);
      const filename = buildExportFilename(selectedPalace.name, "json", {
        fallback: "noexp-palace",
        uniqueSuffix: selectedPalace.id.slice(0, 8),
      });
      triggerTextDownload(json, filename, "application/json;charset=utf-8");
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || !selectedPalace) return;
    setBusy(true);
    try {
      const rawText = await file.text();
      const parsed = parsePalaceImportJson(rawText, selectedPalace.id);
      if (!parsed) {
        notify(t("memory.importInvalid"), "error");
        return;
      }
      const imported = await ipc.importPalace({
        palaceId: selectedPalace.id,
        entries: parsed,
      });
      notify(t("memory.importSuccess", { count: imported }), "info");
      await refreshEntries(selectedPalace.id);
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    } finally {
      setBusy(false);
    }
  };

  const handleRebuildIndex = async () => {
    if (!selectedPalace) return;
    setBusy(true);
    try {
      const count = await ipc.rebuildPalaceIndex(selectedPalace.id);
      notify(t("memory.rebuildSuccess", { count }), "info");
    } catch (err) {
      notify(extractErrorMessage(err), "error");
    } finally {
      setBusy(false);
    }
  };

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("memory.title")}
      subtitle={t("memory.subtitle")}
      widthClass="w-full sm:w-[490px]"
    >
      <div className="space-y-4">
        <input
          ref={importInputRef}
          type="file"
          accept=".json,application/json"
          onChange={(e) => void handleImportFile(e)}
          className="hidden"
        />

        {statusBanner && (
          <div className="flex items-center justify-between gap-2 rounded-lg bg-elevated border border-hairline px-3 py-1.5 text-[11.5px] text-ink-secondary">
            <span className="truncate">{statusBanner}</span>
            <button
              type="button"
              onClick={() => setStatusBanner(null)}
              aria-label={t("common.close")}
              className="p-0.5 text-ink-muted hover:text-ink-primary"
            >
              <X className="h-3 w-3" />
            </button>
          </div>
        )}

        {/* Palace Tabs + New Button */}
        {palaces.length > 0 && (
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 overflow-x-auto pb-1">
              {palaces.map((p) => {
                const isSelected = p.id === selectedPalace?.id && !editing;
                const isWriteDefault = mountedIds[0] === p.id;
                const isMounted = mountedIds.includes(p.id);
                return (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => {
                      setEditing(false);
                      setConfirmDeleteId(null);
                      setActivePalaceId(p.id);
                    }}
                    className={cn(
                      "inline-flex items-center gap-1.5 h-7 px-2.5 rounded-lg border text-[12px] shrink-0 transition-all duration-[150ms]",
                      isSelected
                        ? "bg-elevated border-strong text-ink-primary"
                        : "bg-canvas/70 border-hairline text-ink-secondary hover:text-ink-primary",
                    )}
                  >
                    <span
                      className={cn(
                        "h-1.5 w-1.5 rounded-full",
                        isWriteDefault
                          ? "bg-accent-warm"
                          : isMounted
                            ? "bg-accent-emerald"
                            : "bg-ink-muted/50",
                      )}
                    />
                    <span className="truncate max-w-[120px]">{p.name}</span>
                  </button>
                );
              })}
            </div>
            <Button variant="outline" size="xs" onClick={startCreate}>
              <Plus className="h-3 w-3" />
              {t("memory.newPalace")}
            </Button>
          </div>
        )}

        {/* Create / Edit Palace Form */}
        {editing && draft ? (
          <div className="rounded-xl bg-elevated/80 border border-hairline p-4 space-y-3 animate-surface-enter">
            <div className="text-[12.5px] font-medium text-ink-primary">
              {draft.id ? t("memory.editPalace") : t("memory.newPalace")}
            </div>

            {formError && (
              <div
                role="alert"
                className="rounded-lg bg-[var(--accent-rose-soft)] border border-accent-rose/35 px-2.5 py-1.5 text-[11.5px] text-accent-rose"
              >
                {formError}
              </div>
            )}

            <div className="space-y-1">
              <label className="text-[11px] text-ink-secondary">
                {t("memory.palaceName")}
              </label>
              <input
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                placeholder={t("memory.palaceNamePlaceholder")}
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
              />
            </div>

            <div className="space-y-1">
              <label className="text-[11px] text-ink-secondary">
                {t("memory.backend")}
              </label>
              <select
                value={draft.backend}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    backend: e.target.value as MemoryBackendKind,
                  })
                }
                className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
              >
                <option value="embedded_sqlite">
                  {t("memory.backend.embedded")}
                </option>
                <option value="qdrant">{t("memory.backend.qdrant")}</option>
              </select>
            </div>

            {draft.backend === "qdrant" && (
              <div className="space-y-2.5 rounded-lg bg-canvas/70 border border-hairline p-2.5">
                <div className="space-y-1">
                  <label className="text-[11px] text-ink-secondary">
                    {t("memory.externalUrl")}
                  </label>
                  <input
                    value={draft.externalUrl ?? ""}
                    onChange={(e) =>
                      setDraft({ ...draft, externalUrl: e.target.value })
                    }
                    placeholder={t("memory.externalUrlPlaceholder")}
                    className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
                  />
                </div>
                <div className="space-y-1">
                  <div className="flex items-center justify-between">
                    <label className="text-[11px] text-ink-secondary">
                      {t("memory.externalApiKey")}
                    </label>
                    {draft.hasExternalApiKey && (
                      <Badge variant="emerald" className="text-[9.5px]">
                        {t("memory.externalApiKeySaved")}
                      </Badge>
                    )}
                  </div>
                  <input
                    type="password"
                    value={draft.externalApiKey ?? ""}
                    onChange={(e) =>
                      setDraft({ ...draft, externalApiKey: e.target.value })
                    }
                    placeholder={t("memory.externalApiKeyPlaceholder")}
                    className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
                  />
                </div>
              </div>
            )}

            <div className="flex items-center justify-between pt-1">
              <div className="pr-3">
                <div className="text-[12px] text-ink-primary">
                  {t("memory.keywordOnly")}
                </div>
                <div className="text-[11px] text-ink-muted">
                  {t("memory.keywordOnlyHint")}
                </div>
              </div>
              <Switch
                checked={draft.keywordOnly}
                onCheckedChange={(checked) =>
                  setDraft({ ...draft, keywordOnly: checked })
                }
                label={t("memory.keywordOnly")}
              />
            </div>

            {!draft.keywordOnly && (
              <div className="grid grid-cols-2 gap-2.5">
                <div className="space-y-1">
                  <label className="text-[11px] text-ink-secondary">
                    {t("memory.embeddingModel")}
                  </label>
                  <input
                    value={draft.embeddingModel}
                    onChange={(e) =>
                      setDraft({ ...draft, embeddingModel: e.target.value })
                    }
                    className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[11.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
                  />
                </div>
                <div className="space-y-1">
                  <label className="text-[11px] text-ink-secondary">
                    {t("memory.embeddingDim")}
                  </label>
                  <input
                    type="number"
                    min={1}
                    value={draft.embeddingDim}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        embeddingDim: Number(e.target.value) || 1536,
                      })
                    }
                    className="w-full h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[11.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
                  />
                </div>
              </div>
            )}

            <div className="flex items-center justify-end gap-2 pt-2 border-t border-hairline">
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setEditing(false)}
              >
                {t("common.cancel")}
              </Button>
              <Button
                variant="accent"
                size="sm"
                disabled={busy}
                onClick={() => void handleSavePalace()}
              >
                <Save className="h-3.5 w-3.5" />
                {t("memory.savePalace")}
              </Button>
            </div>
          </div>
        ) : selectedPalace ? (
          <>
            {/* Active Palace Card & Multi-Read/Single-Write Mount Controls */}
            <div className="rounded-xl bg-elevated/75 border border-hairline p-4 space-y-3">
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-2 flex-wrap">
                    <Database className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                    <span className="text-[13.5px] font-semibold text-ink-primary truncate">
                      {selectedPalace.name}
                    </span>
                    <Badge variant="neutral" className="text-[9.5px]">
                      {selectedPalace.backend === "qdrant"
                        ? "Qdrant"
                        : "SQLite"}
                    </Badge>
                    {selectedPalace.keywordOnly && (
                      <Badge variant="cool" className="text-[9.5px]">
                        {t("memory.keywordOnly")}
                      </Badge>
                    )}
                  </div>
                  {selectedPalace.externalUrl && (
                    <div className="font-mono text-[11px] text-ink-muted mt-1 truncate">
                      {selectedPalace.externalUrl}
                    </div>
                  )}
                </div>

                <div className="flex items-center gap-1 shrink-0">
                  <Button
                    variant="ghost"
                    size="icon"
                    className="h-6 w-6"
                    onClick={() => startEdit(selectedPalace)}
                    aria-label={t("memory.editPalace")}
                  >
                    <Pencil className="h-3.5 w-3.5" />
                  </Button>
                  {confirmDeleteId === selectedPalace.id ? (
                    <div className="flex items-center gap-0.5">
                      <Button
                        variant="danger"
                        size="icon"
                        className="h-6 w-6"
                        onClick={() => void handleDeletePalace(selectedPalace.id)}
                        aria-label={t("memory.deletePalace")}
                      >
                        <Check className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon"
                        className="h-6 w-6"
                        onClick={() => setConfirmDeleteId(null)}
                        aria-label={t("common.cancel")}
                      >
                        <X className="h-3.5 w-3.5" />
                      </Button>
                    </div>
                  ) : (
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6 text-ink-muted hover:text-accent-rose"
                      onClick={() => setConfirmDeleteId(selectedPalace.id)}
                      aria-label={t("memory.deletePalace")}
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </Button>
                  )}
                </div>
              </div>

              {/* Conversation Mounting Strip (palaceIds[0] = sole write target) */}
              {conversationId && (
                <div className="pt-2 border-t border-hairline space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] font-medium text-ink-secondary">
                      {t("memory.mountSection")}
                    </span>
                    <div className="flex items-center gap-1.5">
                      <Button
                        variant={
                          mountedIds.includes(selectedPalace.id)
                            ? "outline"
                            : "accent"
                        }
                        size="xs"
                        onClick={() => void handleToggleMount(selectedPalace.id)}
                      >
                        {mountedIds.includes(selectedPalace.id)
                          ? t("memory.mountedRead")
                          : t("memory.notMounted")}
                      </Button>
                      {mountedIds[0] === selectedPalace.id ? (
                        <Badge variant="warm" className="text-[10px]">
                          <Star className="h-2.5 w-2.5 fill-current" />
                          {t("memory.defaultWrite")}
                        </Badge>
                      ) : (
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={() =>
                            void handleSetWritable(selectedPalace.id)
                          }
                        >
                          {t("memory.setDefaultWrite")}
                        </Button>
                      )}
                    </div>
                  </div>
                  <p className="text-[10.5px] text-ink-muted leading-snug">
                    {t("memory.mountHint")}
                  </p>
                </div>
              )}

              {/* Maintenance Actions: Export / Import / Rebuild Index */}
              <div className="pt-2 border-t border-hairline flex flex-wrap items-center gap-1.5">
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onClick={() => void handleExport()}
                >
                  <Download className="h-3 w-3" />
                  {t("memory.exportJson")}
                </Button>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onClick={() => importInputRef.current?.click()}
                >
                  <Upload className="h-3 w-3" />
                  {t("memory.importJson")}
                </Button>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={busy}
                  onClick={() => void handleRebuildIndex()}
                >
                  <RefreshCw className="h-3 w-3" />
                  {t("memory.rebuildIndex")}
                </Button>
              </div>
            </div>

            {/* Manual Explicit Memory Add */}
            <div className="rounded-xl bg-canvas border border-hairline p-3 space-y-2">
              <div className="flex items-center gap-2">
                <input
                  value={newRoom}
                  onChange={(e) => setNewRoom(e.target.value)}
                  placeholder={t("memory.addEntryRoom")}
                  className="w-28 h-8 px-2 rounded-lg bg-elevated border border-hairline font-mono text-[11.5px] text-ink-primary focus:outline-none focus:border-accent-warm/60"
                />
                <input
                  value={newContent}
                  onChange={(e) => setNewContent(e.target.value)}
                  placeholder={t("memory.addEntryPlaceholder")}
                  className="flex-1 h-8 px-2.5 rounded-lg bg-elevated border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
                />
                <Button
                  variant="accent"
                  size="xs"
                  className="h-8"
                  disabled={busy || !newContent.trim()}
                  onClick={() => void handleRememberManual()}
                >
                  {t("memory.addEntryButton")}
                </Button>
              </div>
            </div>

            {/* Memory Entries Search & Inspector */}
            <div className="space-y-2.5">
              <div className="flex items-center justify-between">
                <span className="text-[12px] font-medium text-ink-primary">
                  {t("memory.entriesTitle", { count: entries.length })}
                </span>
                {loadingEntries && (
                  <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-muted" />
                )}
              </div>

              <div className="flex items-center gap-2">
                <div className="relative flex-1">
                  <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-ink-muted" />
                  <input
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder={t("memory.searchEntries")}
                    className="w-full h-8 pl-8 pr-2.5 rounded-lg bg-canvas border border-hairline text-[12px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong"
                  />
                </div>
                <input
                  value={roomFilter}
                  onChange={(e) => setRoomFilter(e.target.value)}
                  placeholder={t("memory.roomFilterPlaceholder")}
                  className="w-32 h-8 px-2.5 rounded-lg bg-canvas border border-hairline font-mono text-[11.5px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-strong"
                />
              </div>

              {entries.length === 0 ? (
                <div className="rounded-xl bg-canvas border border-hairline py-8 text-center text-[12px] text-ink-muted">
                  {t("memory.emptyEntries")}
                </div>
              ) : (
                <div className="space-y-2 max-h-[300px] overflow-y-auto pr-0.5">
                  {entries.map((entry) => (
                    <div
                      key={entry.id}
                      className="rounded-xl bg-elevated/60 border border-hairline p-3 space-y-1.5"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-1.5 min-w-0">
                          <Badge variant="neutral" className="font-mono text-[9.5px]">
                            {entry.room}
                          </Badge>
                          <Badge
                            variant={
                              entry.source === "auto_distill" ? "cool" : "warm"
                            }
                            className="text-[9.5px]"
                          >
                            {t(SOURCE_KEYS[entry.source])}
                          </Badge>
                        </div>
                        <button
                          type="button"
                          onClick={() => void handleDeleteEntry(entry)}
                          aria-label={t("memory.deleteEntry")}
                          className="p-1 rounded text-ink-muted hover:text-accent-rose hover:bg-[var(--accent-rose-soft)] transition-colors"
                        >
                          <Trash2 className="h-3 w-3" />
                        </button>
                      </div>
                      <p className="text-[12px] leading-relaxed text-ink-primary whitespace-pre-wrap">
                        {entry.content}
                      </p>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </>
        ) : (
          <div className="py-12 px-4 flex flex-col items-center text-center space-y-3">
            <div className="h-10 w-10 rounded-xl bg-elevated border border-hairline flex items-center justify-center">
              <Brain className="h-5 w-5 text-accent-warm" />
            </div>
            <div className="space-y-1">
              <div className="text-[13.5px] font-medium text-ink-primary">
                {t("memory.emptyPalacesTitle")}
              </div>
              <p className="text-[12px] text-ink-muted max-w-[280px]">
                {t("memory.emptyPalacesDesc")}
              </p>
            </div>
            <Button variant="accent" size="sm" onClick={startCreate}>
              <Plus className="h-3.5 w-3.5" />
              {t("memory.createPalace")}
            </Button>
          </div>
        )}
      </div>
    </Drawer>
  );
}
