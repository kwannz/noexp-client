import { useEffect, useMemo, useState } from "react";
import { randomUuid } from "@/core/randomId";
import { AlertCircle, Plus, Trash2, Users } from "lucide-react";
import type { GroupBot, GroupRoundPayload, GroupTurnEnd, ModelSpec, PalaceConfig, ReasoningEffort } from "@/core/bindings";
import { M6_ROLE_CARDS } from "@/core/atMentions";
import { useI18n } from "@/core/i18n";
import { REASONING_EFFORTS } from "@/core/models";
import { ipc } from "@/core/transport";
import { describeAppError } from "@/core/errors";
import { cn } from "@/ui/utils";
import { type GroupModeChoice, useGroupStore } from "@/features/chat/groupStore";

interface GroupMembersBarProps {
  conversationId: string | null;
  /** The current key's model directory (Settings → Sync models). */
  models: ModelSpec[];
  className?: string;
}

const MODES: GroupModeChoice[] = ["round_robin", "parallel", "moderator"];
const field = "rounded-md border border-hairline bg-elevated px-1.5 py-1 text-[11.5px] text-ink-primary";

function newBot(models: ModelSpec[], index: number): GroupBot {
  return { id: randomUuid(), name: `Bot ${index + 1}`, modelId: models[0]?.id ?? "", role: null, reasoningEffort: "default", palaceId: null };
}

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

/** GC-01: members of the open conversation, how they take turns, and how the last round ended. */
export function GroupMembersBar({ conversationId, models, className }: GroupMembersBarProps) {
  const { t } = useI18n();
  const group = useGroupStore((state) => (conversationId ? state.groups[conversationId] : undefined));
  const patch = useGroupStore((state) => state.patch);
  const [draft, setDraft] = useState<GroupBot[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const editing = Boolean(group?.editing);
  const [saving, setSaving] = useState(false);
  const [palaces, setPalaces] = useState<PalaceConfig[] | null>(null);

  useEffect(() => {
    if (!conversationId || group?.loaded) return;
    let live = true;
    ipc.listGroupBots(conversationId).then(
      (bots) => { if (live) patch(conversationId, { bots, loaded: true }); },
      (err: unknown) => { if (live) setError(describeAppError(err, t).summary); },
    );
    return () => { live = false; };
  }, [conversationId, group?.loaded, patch]);

  useEffect(() => {
    if (!editing) {
      setDraft(null);
      return;
    }
    let live = true;
    setPalaces(null);
    ipc.listPalaces().then(
      (found) => { if (live) setPalaces(found); },
      (err: unknown) => { if (live) setError(describeAppError(err, t).summary); },
    );
    return () => { live = false; };
  }, [editing]);
  const bots = group?.bots ?? [];
  // The editor's first rows come from the saved members, so it renders complete on first paint.
  const firstRows = useMemo(() => (bots.length > 0 ? bots : [newBot(models, 0)]), [bots, models]);
  const rows = editing ? draft ?? firstRows : null;
  // A member whose palace was deleted gets a new one when saved; known once the palace list loads.
  const isStale = (bot: GroupBot) => Boolean(palaces && bot.palaceId && !palaces.some((palace) => palace.id === bot.palaceId));
  // A conversation that never used a group keeps its usual layout; the header offers "Group chat".
  if (!conversationId || (bots.length === 0 && !editing && !error)) return null;
  const round = group?.lastRound ?? null;
  const turnOf = (id: string) => round?.turns.filter((turn) => turn.botId === id).slice(-1)[0];

  const save = async () => {
    if (!rows) return;
    setSaving(true);
    setError(null);
    try {
      const saved = await ipc.saveGroupBots(conversationId, rows.map((bot) => (isStale(bot) ? { ...bot, palaceId: null } : bot)));
      patch(conversationId, { bots: saved, loaded: true, editing: false });
    } catch (err) {
      setError(describeAppError(err, t).summary);
    } finally {
      setSaving(false);
    }
  };
  const edit = (index: number, change: Partial<GroupBot>) =>
    setDraft((current) => (current ?? firstRows).map((row, at) => (at === index ? { ...row, ...change } : row)));

  return (
    <section data-testid="group-members-bar" aria-label={t("group.title")}
      className={cn("rounded-xl border border-hairline bg-elevated/50 px-3 py-2 text-[12px] space-y-2", className)}>
      <div className="flex flex-wrap items-center gap-2">
        <Users className="h-3.5 w-3.5 text-accent-warm" />
        <span className="font-medium text-ink-primary">{t("group.title")}</span>
        {bots.length === 0 && !rows && <span className="text-ink-muted">{t("group.empty")}</span>}
        {bots.map((bot) => {
          const turn = turnOf(bot.id);
          return (
            <span key={bot.id} data-testid={`group-member-${bot.id}`}
              className="inline-flex items-center gap-1 rounded-full border border-hairline px-2 py-0.5">
              <span className="text-ink-primary">{bot.name}</span>
              <span className="font-mono text-[10.5px] text-ink-muted">{bot.modelId}</span>
              {turn && <span className={cn("text-[10.5px]", turn.end.kind === "completed" ? "text-accent-emerald" : "text-accent-rose")}>{endLabel(turn.end, t)}</span>}
            </span>
          );
        })}
        {bots.length > 0 && !rows && (
          <>
            <select aria-label={t("group.modeLabel")} className={field} value={group?.mode ?? "round_robin"}
              onChange={(e) => patch(conversationId, { mode: e.target.value as GroupModeChoice })}>
              {MODES.map((mode) => <option key={mode} value={mode}>{t(`group.mode.${mode}`)}</option>)}
            </select>
            {group?.mode === "parallel" && <span className="text-ink-muted">{t("group.parallelReadOnly")}</span>}
            {group?.mode === "moderator" && (
              <select aria-label={t("group.moderatorLabel")} className={field} value={group.moderatorId ?? bots[0].id}
                onChange={(e) => patch(conversationId, { moderatorId: e.target.value })}>
                {bots.map((bot) => <option key={bot.id} value={bot.id}>{bot.name}</option>)}
              </select>
            )}
          </>
        )}
        {!rows && bots.length > 0 && (
          <button type="button" className="ml-auto rounded-md border border-hairline px-2 py-0.5 hover:bg-subtle"
            onClick={() => patch(conversationId, { editing: true })}>
            {t("group.edit")}
          </button>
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
      {rows && (
        <div className="space-y-1.5">
          {models.length === 0 && <p className="text-accent-warm">{t("group.syncModelsFirst")}</p>}
          {rows.map((bot, index) => (
            <div key={bot.id} className="flex flex-wrap items-center gap-1.5">
              <input aria-label={t("group.nameLabel")} className={cn(field, "w-28")} value={bot.name}
                onChange={(e) => edit(index, { name: e.target.value })} />
              <select aria-label={t("group.modelLabel")} className={field} value={bot.modelId}
                onChange={(e) => edit(index, { modelId: e.target.value })}>
                {!models.some((model) => model.id === bot.modelId) && <option value={bot.modelId}>{bot.modelId || t("group.chooseModel")}</option>}
                {models.map((model) => <option key={model.id} value={model.id}>{model.id}</option>)}
              </select>
              <select aria-label={t("group.roleLabel")} className={field} value={bot.role ?? ""}
                onChange={(e) => edit(index, { role: e.target.value || null })}>
                <option value="">{t("group.noRole")}</option>
                {M6_ROLE_CARDS.map((card) => <option key={card.roleId} value={card.roleId}>{t(card.nameKey)}</option>)}
              </select>
              <select aria-label={t("group.effortLabel")} className={field} value={bot.reasoningEffort}
                onChange={(e) => edit(index, { reasoningEffort: e.target.value as ReasoningEffort })}>
                {REASONING_EFFORTS.map((effort) => <option key={effort} value={effort}>{effort === "default" ? t("group.defaultEffort") : effort}</option>)}
              </select>
              <select aria-label={t("group.palaceLabel")} className={cn(field, "max-w-36")} value={isStale(bot) ? "" : bot.palaceId ?? ""}
                onChange={(e) => edit(index, { palaceId: e.target.value || null })}>
                <option value="">{t("group.newPalace")}</option>
                {(palaces ?? []).filter((palace) => palace.id === bot.palaceId || !rows.some((other) => other.palaceId === palace.id))
                  .map((palace) => <option key={palace.id} value={palace.id}>{palace.name}</option>)}
              </select>
              {isStale(bot) && <span className="text-[11px] text-accent-warm">{t("group.palaceDeleted")}</span>}
              <button type="button" aria-label={t("common.removeNamed", { name: bot.name })} className="rounded p-1 hover:bg-subtle"
                onClick={() => setDraft(rows.filter((_, at) => at !== index))}>
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            </div>
          ))}
          <div className="flex items-center gap-2">
            <button type="button" disabled={rows.length >= 8 || models.length === 0}
              className="inline-flex items-center gap-1 rounded-md border border-hairline px-2 py-0.5 disabled:opacity-50"
              onClick={() => setDraft([...rows, newBot(models, rows.length)])}>
              <Plus className="h-3 w-3" />{t("group.add")}
            </button>
            <button type="button" disabled={saving} className="rounded-md bg-accent-warm px-2 py-0.5 text-white disabled:opacity-50"
              onClick={() => void save()}>{saving ? t("common.saving") : t("group.save")}</button>
            <button type="button" className="rounded-md px-2 py-0.5 hover:bg-subtle" onClick={() => { patch(conversationId, { editing: false }); setError(null); }}>{t("common.cancel")}</button>
          </div>
        </div>
      )}
      {error && (
        <p role="alert" className="flex items-start gap-1.5 text-accent-rose">
          <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />{error}
        </p>
      )}
    </section>
  );
}
