/**
 * 职责：Orca 风格群聊房间创建与成员管理弹窗（房间重命名、可复用 Bot 快捷库、真实角色列表、自定义 System Prompt、MCP 开关、暂停/恢复、私聊与删除群聊）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/ui/primitives`、`@/core/transport`、`@/core/atMentions` 与 `./groupBotMeta`。
 * 核心不变量/约束：仅允许选择非生图模型；已删除记忆宫殿保存前自动解绑；成员数须在 1–8 名之间；零 `as` 断言。
 */
import { type ReactNode, useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight, MessageSquare, Pause, Play, Plus, Sparkles, Trash2, Users, X } from "lucide-react";
import { M6_ROLE_CARDS } from "@/core/atMentions";
import type { AgentRoleInfo, GroupBot, ModelSpec, PalaceConfig, ReasoningEffort } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { groupModelsByProvider, REASONING_EFFORTS } from "@/core/models";
import { ipc } from "@/core/transport";
import { Button, Dialog } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  BOT_AVATAR_COLORS, botInitials, createDefaultGroupBots, createOrcaBot, deleteSavedBotProfile,
  encodeBotProfileMeta, loadSavedBotProfiles, parseBotProfileMeta, resolveBotAvatarColor,
  savedBotProfileFromGroupBot, upsertSavedBotProfile, type BotProfileMeta, type SavedBotProfile,
} from "@/features/chat/groupBotMeta";

interface GroupRoomModalProps {
  open: boolean;
  mode: "create" | "manage";
  initialTitle?: string;
  initialBots?: GroupBot[];
  models: ModelSpec[];
  defaultModelId?: string | null;
  onClose: () => void;
  onCreateRoom?: (title: string, bots: GroupBot[]) => Promise<void>;
  onSaveBots?: (bots: GroupBot[]) => Promise<void>;
  onRenameRoom?: (title: string) => Promise<void> | void;
  onDeleteRoom?: () => void;
  onOpenBotHomeChat?: (bot: GroupBot) => void;
}

const EMPTY_BOTS: GroupBot[] = [];
const isReasoningEffort = (val: string): val is ReasoningEffort => REASONING_EFFORTS.some((e) => e === val);
const FIELD = "h-8 rounded-lg border border-hairline bg-canvas px-2 text-xs text-ink-primary focus:border-strong focus:outline-none";
const SELECT_CLS = `${FIELD} appearance-none pr-7 w-full cursor-pointer`;

function nextUniqueBotName(existing: readonly GroupBot[]): string {
  const used = new Set(existing.map((b) => b.name.trim().toLowerCase()));
  let n = 1;
  while (used.has(`bot ${n}`)) n += 1;
  return `Bot ${n}`;
}

function StyledSelect({
  ariaLabel, value, onChange, className, children,
}: {
  ariaLabel: string;
  value: string;
  onChange: (value: string) => void;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className={cn("relative inline-flex items-center", className)}>
      <select aria-label={ariaLabel} value={value} onChange={(e) => onChange(e.target.value)} className={SELECT_CLS}>
        {children}
      </select>
      <ChevronDown className="pointer-events-none absolute right-2 h-3.5 w-3.5 text-ink-muted" />
    </div>
  );
}

export function GroupRoomModal({
  open, mode, initialTitle = "", initialBots = EMPTY_BOTS, models, defaultModelId = null, onClose,
  onCreateRoom, onSaveBots, onRenameRoom, onDeleteRoom, onOpenBotHomeChat,
}: GroupRoomModalProps) {
  const { t } = useI18n();
  const chatModels = models.filter((m) => m.kind !== "image");
  const [title, setTitle] = useState(initialTitle);
  const [rows, setRows] = useState<GroupBot[]>(() => {
    if (!open) return [];
    if (initialBots.length > 0) return initialBots;
    return mode === "create"
      ? createDefaultGroupBots(models, defaultModelId)
      : [createOrcaBot(models, 0, undefined, defaultModelId)];
  });
  const [palaces, setPalaces] = useState<PalaceConfig[] | null>(null);
  const [roles, setRoles] = useState<AgentRoleInfo[]>([]);
  const [savedBots, setSavedBots] = useState<SavedBotProfile[]>([]);
  const [expandedPrompts, setExpandedPrompts] = useState<Record<string, boolean>>({});
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const wasOpenRef = useRef(false);

  useEffect(() => {
    if (!open) {
      wasOpenRef.current = false;
      return;
    }
    if (wasOpenRef.current) return;
    wasOpenRef.current = true;
    setError(null);
    setConfirmDelete(false);
    setExpandedPrompts({});
    setSavedBots(loadSavedBotProfiles());
    setTitle(initialTitle || (mode === "create" ? t("group.defaultRoomTitle") : ""));
    setRows(
      initialBots.length > 0
        ? initialBots
        : mode === "create"
          ? createDefaultGroupBots(models, defaultModelId)
          : [createOrcaBot(models, 0, undefined, defaultModelId)],
    );
    let live = true;
    ipc.listPalaces().then(
      (found) => { if (live) setPalaces(found); },
      (err: unknown) => { if (live) setError(describeAppError(err, t).summary); },
    );
    ipc.listAgentRoles().then(
      (found) => { if (live) setRoles(found); },
      () => { if (live) setRoles([]); },
    );
    return () => { live = false; };
  }, [open, mode, initialTitle, initialBots, models, defaultModelId, t]);

  useEffect(() => {
    if (!open) return;
    const fallback = models.find((m) => m.kind !== "image")?.id ?? defaultModelId ?? "";
    if (!fallback) return;
    setRows((cur) => (cur.some((b) => !b.modelId.trim()) ? cur.map((b) => (b.modelId.trim() ? b : { ...b, modelId: fallback })) : cur));
  }, [open, models, defaultModelId]);

  const roleOptions = roles.length > 0
    ? roles.map((r) => ({ id: r.id, label: r.name || r.id }))
    : M6_ROLE_CARDS.map((card) => ({ id: card.roleId, label: t(card.nameKey) }));

  const isStale = (bot: GroupBot) => Boolean(palaces && bot.palaceId && !palaces.some((p) => p.id === bot.palaceId));
  const editBot = (index: number, patch: Partial<GroupBot>) =>
    setRows((cur) => cur.map((row, at) => (at === index ? { ...row, ...patch } : row)));

  const editMeta = (index: number, patch: Partial<BotProfileMeta>) => {
    setRows((cur) => cur.map((row, at) => {
      if (at !== index) return row;
      const merged: BotProfileMeta = { ...parseBotProfileMeta(row.role), ...patch };
      if (merged.systemPrompt === "") delete merged.systemPrompt;
      return { ...row, role: encodeBotProfileMeta(merged) };
    }));
  };

  const isSavedBotInRoom = (profile: SavedBotProfile) => rows.some((row) => {
    const rowMeta = parseBotProfileMeta(row.role);
    const rowKey = rowMeta.botKey?.trim() || row.id;
    return rowKey === profile.botKey || row.name.trim().toLowerCase() === profile.name.trim().toLowerCase();
  });

  const addFromSavedBot = (profile: SavedBotProfile) => {
    if (rows.length >= 8 || isSavedBotInRoom(profile)) return;
    const modelValid = chatModels.some((m) => m.id === profile.modelId);
    const bot = createOrcaBot(
      models,
      rows.length,
      {
        name: profile.name,
        modelId: modelValid ? profile.modelId : undefined,
        role: profile.role,
        specialty: profile.specialty,
        avatarColor: profile.avatarColor,
        systemPrompt: profile.systemPrompt,
        allowMcp: profile.allowMcp,
        homeConversationId: profile.homeConversationId,
        botKey: profile.botKey,
      },
      defaultModelId,
    );
    setRows((cur) => (cur.length >= 8 ? cur : [...cur, bot]));
  };

  const handleDeleteSavedBot = (botKey: string) => {
    setSavedBots(deleteSavedBotProfile(botKey));
  };

  const buildCleanedRows = () =>
    rows.map((bot) => {
      const meta = parseBotProfileMeta(bot.role);
      const withKey: BotProfileMeta = meta.botKey ? meta : { ...meta, botKey: bot.id };
      const encoded = encodeBotProfileMeta(withKey);
      return { ...(isStale(bot) ? { ...bot, palaceId: null } : bot), role: encoded };
    });

  const handleOpenBotHomeChat = async (botIndex: number) => {
    if (!onOpenBotHomeChat || saving) return;
    const cleaned = buildCleanedRows();
    const target = cleaned[botIndex];
    if (!target) return;
    if (mode === "manage" && onSaveBots && cleaned.length > 0) {
      setSaving(true);
      setError(null);
      try {
        const trimmedTitle = title.trim();
        if (onRenameRoom && trimmedTitle && trimmedTitle !== initialTitle.trim()) {
          await onRenameRoom(trimmedTitle);
        }
        await onSaveBots(cleaned);
        for (const item of cleaned) {
          upsertSavedBotProfile(savedBotProfileFromGroupBot(item));
        }
        setSavedBots(loadSavedBotProfiles());
      } catch (err) {
        setError(describeAppError(err, t).summary);
        return;
      } finally {
        setSaving(false);
      }
    }
    onOpenBotHomeChat(target);
    onClose();
  };

  const handleSubmit = async () => {
    if (rows.length === 0) return;
    setSaving(true);
    setError(null);
    const cleaned = buildCleanedRows();
    try {
      const trimmedTitle = title.trim();
      if (mode === "create") {
        if (!onCreateRoom) return;
        await onCreateRoom(trimmedTitle || t("group.defaultRoomTitle"), cleaned);
      } else {
        if (onRenameRoom && trimmedTitle && trimmedTitle !== initialTitle.trim()) {
          await onRenameRoom(trimmedTitle);
        }
        if (!onSaveBots) return;
        await onSaveBots(cleaned);
      }
      for (const bot of cleaned) {
        upsertSavedBotProfile(savedBotProfileFromGroupBot(bot));
      }
      setSavedBots(loadSavedBotProfiles());
      onClose();
    } catch (err) {
      setError(describeAppError(err, t).summary);
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open={open} onClose={onClose} ariaLabel={t(mode === "create" ? "group.createTitle" : "group.manageTitle")}
      className="w-full max-w-2xl rounded-2xl border border-hairline bg-surface shadow-popover overflow-hidden flex flex-col max-h-[85dvh]">
      <div data-testid="group-room-modal" className="flex flex-col max-h-[85dvh] overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-hairline px-5 py-3.5">
        <div className="flex items-center gap-2">
          <Users className="h-4 w-4 text-ink-secondary" />
          <h2 className="text-sm font-semibold text-ink-primary">{t(mode === "create" ? "group.createTitle" : "group.manageTitle")}</h2>
        </div>
        <div className="flex items-center gap-1.5">
          {mode === "manage" && initialBots.length > 0 && onDeleteRoom && (
            confirmDelete ? (
              <div className="flex items-center gap-1.5">
                <span className="text-xs text-accent-rose">{t("group.deleteRoomConfirm")}</span>
                <Button size="xs" variant="danger" onClick={() => { onDeleteRoom(); onClose(); }}>{t("common.delete")}</Button>
                <Button size="xs" variant="ghost" onClick={() => setConfirmDelete(false)}>{t("common.cancel")}</Button>
              </div>
            ) : (
              <Button size="xs" variant="ghost" onClick={() => setConfirmDelete(true)} className="text-accent-rose hover:bg-[var(--accent-rose-soft)]">
                <Trash2 className="h-3.5 w-3.5" />{t("group.deleteRoom")}
              </Button>
            )
          )}
          <button
            type="button"
            onClick={onClose}
            aria-label={t("common.close")}
            className="grid h-7 w-7 place-items-center rounded-lg text-ink-muted hover:bg-subtle hover:text-ink-primary transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
        {(mode === "create" || onRenameRoom) && (
          <label className="block space-y-1.5">
            <span className="text-xs font-medium text-ink-secondary">{t("group.roomNameLabel")}</span>
            <input type="text" value={title} onChange={(e) => setTitle(e.target.value)}
              placeholder={t("group.roomNamePlaceholder")} className={`${FIELD} w-full`} />
          </label>
        )}

        {savedBots.length > 0 && (
          <div className="rounded-xl border border-hairline bg-canvas/50 px-3 py-2.5 space-y-2">
            <div className="flex items-center gap-1.5 text-[11px] font-medium text-ink-secondary">
              <Sparkles className="h-3 w-3 text-ink-muted" />
              <span>{t("group.savedBotsTitle")}</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {savedBots.map((profile) => {
                const palette = resolveBotAvatarColor({
                  id: profile.botKey,
                  name: profile.name,
                  role: encodeBotProfileMeta({
                    role: profile.role,
                    specialty: profile.specialty,
                    avatarColor: profile.avatarColor,
                    paused: false,
                  }),
                });
                const alreadyInRoom = isSavedBotInRoom(profile);
                return (
                  <div key={profile.botKey} className="inline-flex items-center rounded-full border border-hairline bg-surface pl-1 pr-1 py-0.5 text-[11.5px]">
                    <button
                      type="button"
                      disabled={rows.length >= 8 || alreadyInRoom}
                      title={t("group.savedBotsAddTooltip", { name: profile.name })}
                      onClick={() => addFromSavedBot(profile)}
                      className="inline-flex items-center gap-1.5 pr-1.5 text-ink-primary hover:opacity-80 disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer"
                    >
                      <span className={cn("grid h-4 w-4 shrink-0 place-items-center rounded-full text-[9px] font-semibold", palette.bg, palette.text)}>
                        {botInitials(profile.name)}
                      </span>
                      <span className="font-medium max-w-[110px] truncate">{profile.name}</span>
                      {profile.specialty && <span className="hidden sm:inline text-[10.5px] text-ink-muted max-w-[100px] truncate">· {profile.specialty}</span>}
                    </button>
                    <button
                      type="button"
                      aria-label={t("group.savedBotsDeleteAria", { name: profile.name })}
                      onClick={() => handleDeleteSavedBot(profile.botKey)}
                      className="grid h-4 w-4 place-items-center rounded-full text-ink-muted hover:bg-subtle hover:text-accent-rose"
                    >
                      <X className="h-2.5 w-2.5" />
                    </button>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {chatModels.length === 0 && <p className="text-xs text-accent-warm">{t("group.syncModelsFirst")}</p>}

        <div className="space-y-3">
          {rows.map((bot, index) => {
            const meta = parseBotProfileMeta(bot.role);
            const palette = resolveBotAvatarColor(bot);
            const allowMcp = meta.allowMcp !== false;
            const promptOpen = Boolean(expandedPrompts[bot.id]);
            return (
              <div key={bot.id} className={cn("rounded-xl border border-hairline bg-canvas/60 p-3 space-y-2.5", meta.paused && "opacity-75")}>
                <div className="flex flex-wrap items-center gap-2">
                  <span className={cn("grid h-7 w-7 shrink-0 place-items-center rounded-full text-[11px] font-semibold", palette.bg, palette.text)}>
                    {botInitials(bot.name)}
                  </span>
                  <input aria-label={t("group.nameLabel")} value={bot.name} onChange={(e) => editBot(index, { name: e.target.value })}
                    placeholder={t("group.nameLabel")} className={`${FIELD} w-28 font-medium`} />
                  <StyledSelect ariaLabel={t("group.modelLabel")} value={bot.modelId} onChange={(val) => editBot(index, { modelId: val })}
                    className="min-w-[140px] flex-1">
                    {!chatModels.some((m) => m.id === bot.modelId) && <option value={bot.modelId}>{bot.modelId || t("group.chooseModel")}</option>}
                    {(() => {
                      const groups = groupModelsByProvider(chatModels);
                      return groups.length > 1
                        ? groups.map((g) => (
                          <optgroup key={g.providerId} label={g.label}>
                            {g.items.map((m) => <option key={m.id} value={m.id}>{m.id}</option>)}
                          </optgroup>
                        ))
                        : chatModels.map((m) => <option key={m.id} value={m.id}>{m.id}</option>);
                    })()}
                  </StyledSelect>
                  <div className="flex items-center gap-1" role="group" aria-label={t("group.avatarColorLabel")}>
                    {BOT_AVATAR_COLORS.map((c) => (
                      <button key={c.id} type="button" onClick={() => editMeta(index, { avatarColor: c.id })}
                        aria-label={c.id} aria-pressed={palette.id === c.id}
                        style={{ backgroundColor: c.swatch }}
                        className={cn("h-4 w-4 rounded-full transition-transform", palette.id === c.id ? "ring-2 ring-offset-1 ring-ink-primary scale-110" : "opacity-65 hover:opacity-100")} />
                    ))}
                  </div>
                  <div className="ml-auto flex items-center gap-1">
                    {mode === "manage" && onOpenBotHomeChat && (
                      <Button size="xs" variant="ghost" disabled={saving} title={t("group.openHomeChat")} onClick={() => void handleOpenBotHomeChat(index)}>
                        <MessageSquare className="h-3 w-3" /><span>{t("group.homeChatShort")}</span>
                      </Button>
                    )}
                    <button
                      type="button"
                      aria-pressed={meta.paused}
                      title={t(meta.paused ? "group.resumeBot" : "group.pauseBot")}
                      onClick={() => editMeta(index, { paused: !meta.paused })}
                      className={cn(
                        "inline-flex items-center gap-1 h-6 rounded-full border px-2 text-[11px] font-medium transition-colors",
                        meta.paused
                          ? "border-accent-emerald/40 bg-[var(--accent-emerald-soft)] text-accent-emerald hover:opacity-90"
                          : "border-hairline bg-surface text-ink-secondary hover:border-strong hover:text-ink-primary",
                      )}
                    >
                      {meta.paused ? <Play className="h-2.5 w-2.5" /> : <Pause className="h-2.5 w-2.5" />}
                      <span>{t(meta.paused ? "group.resumeShort" : "group.pauseShort")}</span>
                    </button>
                    <Button size="xs" variant="ghost" aria-label={t("common.removeNamed", { name: bot.name })}
                      onClick={() => setRows((cur) => cur.filter((_, at) => at !== index))}>
                      <Trash2 className="h-3.5 w-3.5 text-accent-rose" />
                    </Button>
                  </div>
                </div>

                <input type="text" value={meta.specialty ?? ""} onChange={(e) => editMeta(index, { specialty: e.target.value || null })}
                  placeholder={t("group.specialtyPlaceholder")} aria-label={t("group.specialtyLabel")}
                  className={`${FIELD} w-full`} />

                <div className="flex flex-wrap items-center gap-2">
                  <StyledSelect ariaLabel={t("group.roleLabel")} value={meta.role ?? ""} onChange={(val) => editMeta(index, { role: val || null })} className="min-w-[120px]">
                    <option value="">{t("group.noRole")}</option>
                    {meta.role && !roleOptions.some((r) => r.id === meta.role) && (
                      <option value={meta.role}>{meta.role}</option>
                    )}
                    {roleOptions.map((r) => <option key={r.id} value={r.id}>{r.label}</option>)}
                  </StyledSelect>
                  <StyledSelect ariaLabel={t("group.effortLabel")} value={bot.reasoningEffort}
                    onChange={(val) => { if (isReasoningEffort(val)) editBot(index, { reasoningEffort: val }); }} className="min-w-[96px]">
                    {REASONING_EFFORTS.map((effort) => <option key={effort} value={effort}>{effort === "default" ? t("group.defaultEffort") : effort}</option>)}
                  </StyledSelect>
                  <StyledSelect ariaLabel={t("group.palaceLabel")} value={isStale(bot) ? "" : bot.palaceId ?? ""}
                    onChange={(val) => editBot(index, { palaceId: val || null })} className="max-w-44 min-w-[130px]">
                    <option value="">{t("group.newPalace")}</option>
                    {(palaces ?? []).filter((p) => p.id === bot.palaceId || !rows.some((other) => other.palaceId === p.id))
                      .map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
                  </StyledSelect>
                  <label className="inline-flex items-center gap-1.5 h-8 rounded-lg border border-hairline bg-canvas px-2 text-[11.5px] text-ink-secondary cursor-pointer select-none">
                    <input
                      type="checkbox"
                      checked={allowMcp}
                      onChange={(e) => editMeta(index, { allowMcp: e.target.checked })}
                      className="accent-[rgb(var(--ink-primary))]"
                    />
                    <span>{t("group.allowMcpLabel")}</span>
                  </label>
                  <button
                    type="button"
                    aria-expanded={promptOpen}
                    onClick={() => setExpandedPrompts((prev) => ({ ...prev, [bot.id]: !prev[bot.id] }))}
                    className="inline-flex items-center gap-1 h-8 rounded-lg px-2 text-[11.5px] text-ink-secondary hover:bg-subtle hover:text-ink-primary"
                  >
                    {promptOpen ? <ChevronDown className="h-3 w-3" /> : <ChevronRight className="h-3 w-3" />}
                    <span>{t("group.systemPromptToggle")}</span>
                    {Boolean(meta.systemPrompt?.trim()) && <span className="h-1.5 w-1.5 rounded-full bg-accent-emerald" />}
                  </button>
                  {isStale(bot) && <span className="text-[11px] text-accent-warm">{t("group.palaceDeleted")}</span>}
                </div>

                {promptOpen && (
                  <textarea
                    rows={2}
                    value={meta.systemPrompt ?? ""}
                    onChange={(e) => editMeta(index, { systemPrompt: e.target.value })}
                    placeholder={t("group.systemPromptPlaceholder")}
                    aria-label={t("group.systemPromptToggle")}
                    className="w-full rounded-lg border border-hairline bg-canvas px-2.5 py-1.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-strong focus:outline-none resize-y"
                  />
                )}
              </div>
            );
          })}
        </div>

        <Button size="xs" variant="outline" disabled={rows.length >= 8 || (chatModels.length === 0 && !defaultModelId)}
          onClick={() => setRows((cur) => [...cur, createOrcaBot(models, cur.length, { name: nextUniqueBotName(cur) }, defaultModelId)])}>
          <Plus className="h-3 w-3" />{t("group.add")}
        </Button>

        {rows.length === 0 && <p role="status" className="text-xs text-accent-warm">{t("group.minOneMemberHint")}</p>}
        {error && <p role="alert" className="text-xs text-accent-rose">{error}</p>}
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-hairline px-5 py-3">
        <Button size="sm" variant="ghost" onClick={onClose}>{t("common.cancel")}</Button>
        <Button
          size="sm"
          variant="outline"
          data-testid="group-room-submit"
          disabled={saving || rows.length === 0}
          onClick={() => void handleSubmit()}
          className="border-transparent bg-[#1f1f1f] text-white hover:bg-[#333] hover:text-white disabled:opacity-45"
        >
          {saving ? t("common.saving") : t(mode === "create" ? "group.createAction" : "group.save")}
        </Button>
      </div>
      </div>
    </Dialog>
  );
}
