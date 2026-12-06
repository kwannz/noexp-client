/**
 * 职责：Orca 风格群聊房间创建与成员管理弹窗（配置 Bot 头像色、名称、对话模型、自由专长描述、专属记忆宫殿、暂停/恢复、进入独立私聊与删除群聊）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/ui/Dialog`、`@/core/transport`、`@/core/atMentions` 与 `./groupBotMeta`。
 * 核心不变量/约束：仅允许选择非生图模型；已删除记忆宫殿保存前自动解绑；成员上限 8 名；零 `as` 断言。
 */
import { useEffect, useRef, useState } from "react";
import { MessageSquare, Pause, Play, Plus, Trash2, Users } from "lucide-react";
import { M6_ROLE_CARDS } from "@/core/atMentions";
import type { GroupBot, ModelSpec, PalaceConfig, ReasoningEffort } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { REASONING_EFFORTS } from "@/core/models";
import { ipc } from "@/core/transport";
import { Button, Dialog } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  BOT_AVATAR_COLORS, botInitials, createOrcaBot, encodeBotProfileMeta, parseBotProfileMeta, resolveBotAvatarColor,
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
  onDeleteRoom?: () => void;
  onOpenBotHomeChat?: (bot: GroupBot) => void;
}

const EMPTY_BOTS: GroupBot[] = [];
const isReasoningEffort = (val: string): val is ReasoningEffort => REASONING_EFFORTS.some((e) => e === val);
const FIELD = "h-8 rounded-lg border border-hairline bg-canvas px-2 text-xs text-ink-primary focus:border-strong focus:outline-none";

export function GroupRoomModal({
  open, mode, initialTitle = "", initialBots = EMPTY_BOTS, models, defaultModelId = null, onClose,
  onCreateRoom, onSaveBots, onDeleteRoom, onOpenBotHomeChat,
}: GroupRoomModalProps) {
  const { t } = useI18n();
  const chatModels = models.filter((m) => m.kind !== "image");
  const [title, setTitle] = useState(initialTitle);
  const [rows, setRows] = useState<GroupBot[]>([]);
  const [palaces, setPalaces] = useState<PalaceConfig[] | null>(null);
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
    setTitle(initialTitle || (mode === "create" ? t("group.defaultRoomTitle") : ""));
    setRows(
      initialBots.length > 0
        ? initialBots
        : mode === "create"
          ? [createOrcaBot(models, 0, { name: "Leo" }, defaultModelId), createOrcaBot(models, 1, { name: "Leon" }, defaultModelId)]
          : [createOrcaBot(models, 0, undefined, defaultModelId)],
    );
    let live = true;
    ipc.listPalaces().then(
      (found) => { if (live) setPalaces(found); },
      (err: unknown) => { if (live) setError(describeAppError(err, t).summary); },
    );
    return () => { live = false; };
  }, [open, mode, initialTitle, initialBots, models, defaultModelId, t]);

  useEffect(() => {
    if (!open) return;
    const fallback = models.find((m) => m.kind !== "image")?.id ?? defaultModelId ?? "";
    if (!fallback) return;
    setRows((cur) => (cur.some((b) => !b.modelId.trim()) ? cur.map((b) => (b.modelId.trim() ? b : { ...b, modelId: fallback })) : cur));
  }, [open, models, defaultModelId]);

  const isStale = (bot: GroupBot) => Boolean(palaces && bot.palaceId && !palaces.some((p) => p.id === bot.palaceId));
  const editBot = (index: number, patch: Partial<GroupBot>) =>
    setRows((cur) => cur.map((row, at) => (at === index ? { ...row, ...patch } : row)));

  const editMeta = (index: number, patch: Partial<{ role: string | null; specialty: string | null; avatarColor: string | null; paused: boolean }>) => {
    setRows((cur) => cur.map((row, at) => {
      if (at !== index) return row;
      const next = { ...parseBotProfileMeta(row.role), ...patch };
      return { ...row, role: encodeBotProfileMeta(next) };
    }));
  };

  const handleSubmit = async () => {
    setSaving(true);
    setError(null);
    const cleaned = rows.map((bot) => (isStale(bot) ? { ...bot, palaceId: null } : bot));
    try {
      if (mode === "create") {
        if (!onCreateRoom) return;
        await onCreateRoom(title.trim() || t("group.defaultRoomTitle"), cleaned);
      } else {
        if (!onSaveBots) return;
        await onSaveBots(cleaned);
      }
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
          <Users className="h-4 w-4 text-accent-warm" />
          <h2 className="text-sm font-semibold text-ink-primary">{t(mode === "create" ? "group.createTitle" : "group.manageTitle")}</h2>
        </div>
        {mode === "manage" && onDeleteRoom && (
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
      </div>

      <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
        {mode === "create" && (
          <label className="block space-y-1.5">
            <span className="text-xs font-medium text-ink-secondary">{t("group.roomNameLabel")}</span>
            <input type="text" value={title} onChange={(e) => setTitle(e.target.value)}
              placeholder={t("group.roomNamePlaceholder")} className={`${FIELD} w-full`} />
          </label>
        )}

        {chatModels.length === 0 && <p className="text-xs text-accent-warm">{t("group.syncModelsFirst")}</p>}

        <div className="space-y-3">
          {rows.map((bot, index) => {
            const meta = parseBotProfileMeta(bot.role);
            const palette = resolveBotAvatarColor(bot);
            return (
              <div key={bot.id} className={cn("rounded-xl border border-hairline bg-canvas/60 p-3 space-y-2.5", meta.paused && "opacity-75")}>
                <div className="flex flex-wrap items-center gap-2">
                  <span className={cn("grid h-7 w-7 shrink-0 place-items-center rounded-full text-[11px] font-semibold", palette.bg, palette.text)}>
                    {botInitials(bot.name)}
                  </span>
                  <input aria-label={t("group.nameLabel")} value={bot.name} onChange={(e) => editBot(index, { name: e.target.value })}
                    placeholder={t("group.nameLabel")} className={`${FIELD} w-32 font-medium`} />
                  <select aria-label={t("group.modelLabel")} value={bot.modelId} onChange={(e) => editBot(index, { modelId: e.target.value })}
                    className={`${FIELD} min-w-[140px] flex-1`}>
                    {!chatModels.some((m) => m.id === bot.modelId) && <option value={bot.modelId}>{bot.modelId || t("group.chooseModel")}</option>}
                    {chatModels.map((m) => <option key={m.id} value={m.id}>{m.id}</option>)}
                  </select>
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
                      <Button size="xs" variant="ghost" title={t("group.openHomeChat")} onClick={() => { onOpenBotHomeChat(bot); onClose(); }}>
                        <MessageSquare className="h-3 w-3" /><span>{t("group.homeChatShort")}</span>
                      </Button>
                    )}
                    <Button size="xs" variant="ghost" aria-pressed={meta.paused}
                      title={t(meta.paused ? "group.resumeBot" : "group.pauseBot")}
                      onClick={() => editMeta(index, { paused: !meta.paused })}>
                      {meta.paused ? <Play className="h-3 w-3 text-accent-emerald" /> : <Pause className="h-3 w-3 text-ink-muted" />}
                    </Button>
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
                  <select aria-label={t("group.roleLabel")} value={meta.role ?? ""} onChange={(e) => editMeta(index, { role: e.target.value || null })} className={FIELD}>
                    <option value="">{t("group.noRole")}</option>
                    {M6_ROLE_CARDS.map((card) => <option key={card.roleId} value={card.roleId}>{t(card.nameKey)}</option>)}
                  </select>
                  <select aria-label={t("group.effortLabel")} value={bot.reasoningEffort}
                    onChange={(e) => { if (isReasoningEffort(e.target.value)) editBot(index, { reasoningEffort: e.target.value }); }} className={FIELD}>
                    {REASONING_EFFORTS.map((effort) => <option key={effort} value={effort}>{effort === "default" ? t("group.defaultEffort") : effort}</option>)}
                  </select>
                  <select aria-label={t("group.palaceLabel")} value={isStale(bot) ? "" : bot.palaceId ?? ""}
                    onChange={(e) => editBot(index, { palaceId: e.target.value || null })} className={`${FIELD} max-w-44`}>
                    <option value="">{t("group.newPalace")}</option>
                    {(palaces ?? []).filter((p) => p.id === bot.palaceId || !rows.some((other) => other.palaceId === p.id))
                      .map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
                  </select>
                  {isStale(bot) && <span className="text-[11px] text-accent-warm">{t("group.palaceDeleted")}</span>}
                </div>
              </div>
            );
          })}
        </div>

        <Button size="xs" variant="outline" disabled={rows.length >= 8 || (chatModels.length === 0 && !defaultModelId)}
          onClick={() => setRows((cur) => [...cur, createOrcaBot(models, cur.length, undefined, defaultModelId)])}>
          <Plus className="h-3 w-3" />{t("group.add")}
        </Button>

        {error && <p role="alert" className="text-xs text-accent-rose">{error}</p>}
      </div>

      <div className="flex items-center justify-end gap-2 border-t border-hairline px-5 py-3">
        <Button size="sm" variant="ghost" onClick={onClose}>{t("common.cancel")}</Button>
        <Button size="sm" variant="accent" data-testid="group-room-submit" disabled={saving || (mode === "create" && rows.length === 0)} onClick={() => void handleSubmit()}>
          {saving ? t("common.saving") : t(mode === "create" ? "group.createAction" : "group.save")}
        </Button>
      </div>
      </div>
    </Dialog>
  );
}
