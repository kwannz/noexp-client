/**
 * 职责：Orca 风格群聊房间顶栏、空房间成员卡片欢迎态（`GroupRoomEmptyState`）与回合状态条（彩色 Bot 头像点击 `@` 提及、暂停态标识、发言模式切换与成员管理弹窗）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/core/transport`、`./groupStore`、`./groupBotMeta` 与 `./GroupRoomModal`。
 * 核心不变量/约束：保留 `group-members-bar`、`group-member-*`、`group-round-result` 测试锚点；所有下拉采用自定义箭头；零 `as` 断言。
 */
import { useEffect, useState } from "react";
import { AlertCircle, AtSign, ChevronDown, MessageSquare, Pause, Plus, Settings2, Trash2, Users } from "lucide-react";
import type { GroupBot, GroupRoundPayload, GroupTurnEnd, ModelSpec } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { botInitials, parseBotProfileMeta, resolveBotAvatarColor } from "@/features/chat/groupBotMeta";
import { GroupRoomModal } from "@/features/chat/GroupRoomModal";
import { type GroupModeChoice, useGroupStore } from "@/features/chat/groupStore";

interface GroupMembersBarProps {
  conversationId: string | null;
  roomTitle?: string;
  models: ModelSpec[];
  defaultModelId?: string | null;
  className?: string;
  onMentionBot?: (name: string) => void;
  onRenameRoom?: (title: string) => Promise<void> | void;
  onDeleteGroupRoom?: (conversationId: string) => void;
  onOpenBotHomeChat?: (bot: GroupBot) => void;
  onBotsSaved?: () => void;
}

const MODES: readonly GroupModeChoice[] = ["round_robin", "parallel", "moderator"];
const isGroupMode = (val: string): val is GroupModeChoice => MODES.some((m) => m === val);
const field = "appearance-none rounded-md border border-hairline bg-canvas pl-2 pr-6 py-1 text-[11.5px] text-ink-primary focus:border-strong focus:outline-none cursor-pointer";

function endLabel(end: GroupTurnEnd, t: ReturnType<typeof useI18n>["t"]): string {
  switch (end.kind) {
    case "completed": return t("group.end.completed");
    case "cancelled": return t("group.end.cancelled");
    case "failed": return t("group.end.failed", { code: end.code });
    case "unavailable": return t("group.end.unavailable");
  }
}

function stopLabel(round: GroupRoundPayload, t: ReturnType<typeof useI18n>["t"]): string {
  switch (round.stop.kind) {
    case "finished": return t("group.stop.finished");
    case "turn_limit": return t("group.stop.turnLimit");
    case "cancelled": return t("group.stop.cancelled");
    case "needs_user": return t("group.stop.needsUser");
    case "moderator_error": return t("group.stop.moderatorError", { message: round.stop.message });
  }
}

export function GroupMembersBar({
  conversationId, roomTitle, models, defaultModelId = null, className, onMentionBot, onRenameRoom, onDeleteGroupRoom, onOpenBotHomeChat, onBotsSaved,
}: GroupMembersBarProps) {
  const { t } = useI18n();
  const group = useGroupStore((state) => (conversationId ? state.groups[conversationId] : undefined));
  const patch = useGroupStore((state) => state.patch);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const editing = Boolean(group?.editing);

  useEffect(() => {
    if (!conversationId || group?.loaded) return;
    let live = true;
    ipc.listGroupBots(conversationId).then(
      (bots) => { if (live) patch(conversationId, { bots, loaded: true }); },
      (err: unknown) => { if (live) setError(describeAppError(err, t).summary); },
    );
    return () => { live = false; };
  }, [conversationId, group?.loaded, patch, t]);

  const bots = group?.bots ?? [];
  if (!conversationId || (bots.length === 0 && !editing && !error)) return null;

  const activeBots = bots.filter((b) => !parseBotProfileMeta(b.role).paused);
  const round = group?.lastRound ?? null;
  const turnOf = (id: string) => round?.turns.filter((turn) => turn.botId === id).slice(-1)[0];

  const handleSaveBots = async (nextBots: GroupBot[]) => {
    const saved = await ipc.saveGroupBots(conversationId, nextBots);
    patch(conversationId, { bots: saved, loaded: true, editing: false });
    onBotsSaved?.();
  };

  return (
    <>
      <section data-testid="group-members-bar" aria-label={t("group.title")}
        className={cn("rounded-xl border border-hairline bg-surface px-3 py-2 text-[12px] space-y-2 shadow-sm", className)}>
        <div className="flex flex-wrap items-center gap-2">
          <Users className="h-3.5 w-3.5 text-accent-warm shrink-0" />
          <span className="font-medium text-ink-primary">{t("group.title")}</span>
          {bots.length === 0 && <span className="text-ink-muted">{t("group.empty")}</span>}
          {bots.map((bot) => {
            const meta = parseBotProfileMeta(bot.role);
            const palette = resolveBotAvatarColor(bot);
            const turn = turnOf(bot.id);
            return (
              <button key={bot.id} type="button" data-testid={`group-member-${bot.id}`}
                disabled={meta.paused || !onMentionBot}
                title={meta.specialty || bot.modelId}
                onClick={() => { if (!meta.paused) onMentionBot?.(bot.name); }}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-full border border-hairline bg-canvas/70 pl-1 pr-2.5 py-0.5 text-left transition-colors",
                  meta.paused ? "opacity-55 cursor-default" : onMentionBot && "hover:border-strong hover:bg-subtle cursor-pointer",
                )}>
                <span className={cn("grid h-4 w-4 shrink-0 place-items-center rounded-full text-[9px] font-semibold", palette.bg, palette.text)}>
                  {botInitials(bot.name)}
                </span>
                <span className="text-ink-primary font-medium">{bot.name}</span>
                {meta.paused && <Pause className="h-2.5 w-2.5 text-ink-muted" />}
                {!meta.paused && (meta.specialty || bot.modelId) && (
                  <span className="hidden lg:inline max-w-[110px] truncate text-[10.5px] text-ink-muted">{meta.specialty || bot.modelId}</span>
                )}
                {turn && (
                  <span className={cn("text-[10.5px]", turn.end.kind === "completed" ? "text-accent-emerald" : "text-accent-rose")}>
                    {endLabel(turn.end, t)}
                  </span>
                )}
              </button>
            );
          })}
          {bots.length > 0 && (
            <div className="ml-auto flex flex-wrap items-center gap-1.5">
              <div className="relative inline-flex items-center">
                <select aria-label={t("group.modeLabel")} className={field} value={group?.mode ?? "moderator"}
                  onChange={(e) => { if (isGroupMode(e.target.value)) patch(conversationId, { mode: e.target.value }); }}>
                  {MODES.map((mode) => <option key={mode} value={mode}>{t(`group.mode.${mode}`)}</option>)}
                </select>
                <ChevronDown className="pointer-events-none absolute right-1.5 h-3 w-3 text-ink-muted" />
              </div>
              {group?.mode === "parallel" && <span className="text-ink-muted text-[11px]">{t("group.parallelReadOnly")}</span>}
              {group?.mode === "moderator" && activeBots.length > 0 && (
                <div className="relative inline-flex items-center">
                  <select aria-label={t("group.moderatorLabel")} className={field}
                    value={activeBots.some((b) => b.id === group.moderatorId) ? (group.moderatorId ?? activeBots[0].id) : activeBots[0].id}
                    onChange={(e) => patch(conversationId, { moderatorId: e.target.value })}>
                    {activeBots.map((bot) => <option key={bot.id} value={bot.id}>{bot.name}</option>)}
                  </select>
                  <ChevronDown className="pointer-events-none absolute right-1.5 h-3 w-3 text-ink-muted" />
                </div>
              )}
              <button type="button" className="inline-flex items-center gap-1 rounded-md border border-hairline px-2 py-0.5 text-ink-secondary hover:bg-subtle hover:text-ink-primary"
                onClick={() => patch(conversationId, { editing: true })}>
                <Settings2 className="h-3 w-3" /><span>{t("group.edit")}</span>
              </button>
              {onDeleteGroupRoom && (
                confirmDelete ? (
                  <span className="inline-flex items-center gap-1">
                    <button type="button" data-testid="group-delete-confirm" onClick={() => { setConfirmDelete(false); onDeleteGroupRoom(conversationId); }}
                      className="rounded-md bg-[var(--accent-rose-soft)] px-2 py-0.5 text-accent-rose font-medium">{t("common.delete")}</button>
                    <button type="button" onClick={() => setConfirmDelete(false)} className="rounded-md px-1.5 py-0.5 text-ink-muted hover:bg-subtle">{t("common.cancel")}</button>
                  </span>
                ) : (
                  <button type="button" data-testid="group-delete-trigger" aria-label={t("group.deleteRoom")} title={t("group.deleteRoom")}
                    onClick={() => setConfirmDelete(true)}
                    className="rounded-md p-1 text-ink-muted hover:bg-[var(--accent-rose-soft)] hover:text-accent-rose">
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                )
              )}
            </div>
          )}
        </div>
        {group?.activeRoundId && <p role="status" className="text-ink-secondary">{t("group.running")}</p>}
        {!group?.activeRoundId && round && (
          <p role="status" data-testid="group-round-result" className={cn(round.stop.kind === "finished" ? "text-ink-secondary" : "text-accent-warm")}>
            {stopLabel(round, t)}
            {round.turns.filter((turn) => turn.end.kind === "failed" || turn.end.kind === "unavailable").map((turn) => {
              const name = bots.find((bot) => bot.id === turn.botId)?.name ?? t("group.formerMember");
              const detail = turn.end.kind === "failed" ? turn.end.message : turn.end.kind === "unavailable" ? turn.end.reason : "";
              return <span key={`${turn.botId}-${turn.messageId ?? ""}`} className="block text-accent-rose">{name}: {detail}</span>;
            })}
            {(round.notices ?? []).map((notice) => (
              <span key={`${notice.kind}-${notice.botId}`} className="block text-accent-warm">
                {t("group.notice.memoryNotSaved", { name: bots.find((bot) => bot.id === notice.botId)?.name ?? t("group.formerMember"), code: notice.code })}
              </span>
            ))}
          </p>
        )}
        {error && <p role="alert" className="flex items-center gap-1 text-accent-rose"><AlertCircle className="h-3.5 w-3.5" />{error}</p>}
      </section>

      <GroupRoomModal
        open={editing}
        mode="manage"
        initialTitle={roomTitle}
        initialBots={bots}
        models={models}
        defaultModelId={defaultModelId}
        onClose={() => patch(conversationId, { editing: false })}
        onSaveBots={handleSaveBots}
        onRenameRoom={onRenameRoom}
        onDeleteRoom={onDeleteGroupRoom ? () => onDeleteGroupRoom(conversationId) : undefined}
        onOpenBotHomeChat={onOpenBotHomeChat}
      />
    </>
  );
}

export interface GroupRoomEmptyStateProps {
  roomTitle: string;
  bots: GroupBot[];
  onMentionBot?: (name: string) => void;
  onOpenBotHomeChat?: (bot: GroupBot) => void;
  onManageRoom?: () => void;
}

export function GroupRoomEmptyState({
  roomTitle, bots, onMentionBot, onOpenBotHomeChat, onManageRoom,
}: GroupRoomEmptyStateProps) {
  const { t } = useI18n();
  return (
    <div data-testid="group-room-empty-state" className="mx-auto w-full max-w-[700px] py-8 px-2 space-y-6 animate-surface-enter">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="space-y-1">
          <div className="inline-flex items-center gap-2 text-ink-primary">
            <Users className="h-5 w-5 text-ink-secondary" />
            <h2 className="text-xl font-semibold tracking-tight">{roomTitle || t("group.defaultRoomTitle")}</h2>
          </div>
          <p className="text-xs text-ink-secondary">{t("group.emptyRoomSubtitle", { count: bots.length })}</p>
        </div>
        {onManageRoom && (
          <Button size="sm" variant="outline" onClick={onManageRoom}>
            <Plus className="h-3.5 w-3.5" />
            <span>{t("group.manageMembersAction")}</span>
          </Button>
        )}
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
        {bots.map((bot) => {
          const meta = parseBotProfileMeta(bot.role);
          const palette = resolveBotAvatarColor(bot);
          return (
            <div
              key={bot.id}
              data-testid={`group-empty-card-${bot.id}`}
              className={cn(
                "rounded-2xl border border-hairline bg-surface p-3.5 space-y-3 shadow-sm",
                meta.paused && "opacity-65",
              )}
            >
              <div className="flex items-start gap-2.5">
                <span className={cn("grid h-9 w-9 shrink-0 place-items-center rounded-full text-xs font-semibold", palette.bg, palette.text)}>
                  {botInitials(bot.name)}
                </span>
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex items-center gap-1.5">
                    <span className="text-sm font-semibold text-ink-primary truncate">{bot.name}</span>
                    {meta.paused && <Badge variant="neutral" className="text-[10px]"><Pause className="h-2.5 w-2.5" />{t("group.pausedBadge")}</Badge>}
                  </div>
                  <p className="text-xs text-ink-secondary line-clamp-2">
                    {meta.specialty || meta.role || t("group.noRole")}
                  </p>
                  {bot.modelId && (
                    <Badge variant="neutral" className="font-mono text-[10px] max-w-full truncate">{bot.modelId}</Badge>
                  )}
                </div>
              </div>
              <div className="flex items-center gap-1.5 pt-1 border-t border-hairline">
                {onMentionBot && (
                  <Button
                    size="xs"
                    variant="outline"
                    disabled={meta.paused}
                    onClick={() => onMentionBot(bot.name)}
                  >
                    <AtSign className="h-3 w-3" />
                    <span>{bot.name}</span>
                  </Button>
                )}
                {onOpenBotHomeChat && (
                  <Button size="xs" variant="ghost" onClick={() => onOpenBotHomeChat(bot)}>
                    <MessageSquare className="h-3 w-3" />
                    <span>{t("group.homeChatShort")}</span>
                  </Button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
