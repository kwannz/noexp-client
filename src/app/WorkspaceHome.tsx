import type { ComponentType } from "react";
import {
  ArrowRight,
  BookOpen,
  CornerDownRight,
  Film,
  FolderOpen,
  Images,
  Globe,
  ListChecks,
  MousePointerClick,
  Play,
  ShieldCheck,
  Sparkles,
  Timer,
  type LucideProps,
} from "lucide-react";
import type { AskRequest, ConversationTreeView, WorkflowState } from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { PRESS_TRANSITION } from "@/ui/motion";
import { cn } from "@/ui/utils";
import "./workspaceHome.css";

export function showMainWelcome(view: {
  tree: ConversationTreeView | null;
  owner: string | null;
  ready: boolean;
  running: boolean;
  pendingApprovals: readonly Pick<AskRequest, "conversationId">[];
  activeWorkflow: Pick<WorkflowState, "conversationId" | "stage"> | null;
  toolsOpen: boolean;
}): boolean {
  const { tree, owner, ready, running, pendingApprovals, activeWorkflow, toolsOpen } = view;
  const hasActivePendingApproval = Boolean(
    owner && pendingApprovals.some((ask) => ask.conversationId === owner),
  );
  const hasActivePendingPlan = Boolean(
    owner && activeWorkflow && activeWorkflow.conversationId === owner && activeWorkflow.stage === "awaiting_approval",
  );
  return Boolean(owner && tree && tree.conversation.id === owner && !tree.conversation.parentConversationId
    && ready && !running && !hasActivePendingApproval && !hasActivePendingPlan && !toolsOpen
    && !tree.conversation.rootMessageId && tree.activePath.length === 0 && tree.interruptedRuns.length === 0);
}

/** CREAO's compact dark button: primary ink, light text, an arrow. */
const DARK_BUTTON = cn(
  "inline-flex shrink-0 items-center gap-1.5 h-8 px-3 rounded-md bg-primary text-primary-ink text-sm font-medium",
  "hover:opacity-90 active:scale-[0.98] duration-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/40 focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
  PRESS_TRANSITION,
);

interface StartingPoint {
  id: string;
  title: TranslationKey;
  description: TranslationKey;
  action: TranslationKey;
  /** The steps drawn in the card's picture, left to right. */
  steps: ComponentType<LucideProps>[];
  onClick: () => void;
}

/**
 * What the empty-chat home offers under the composer (CREAO-UI-01 / ADR-019). Every entry opens a
 * real noexp capability: the workspace folder, this chat's video studio (CREAO-17; absent until the
 * chat exists), the workflow planner, the skills library and the browser of the right tool area. The card pictures are the steps of that capability drawn with
 * line icons, not sample content.
 */
export function WorkspaceHomeActions({ bound, onFiles, onVideo, onWorkflow, onSkills, onBrowser }: {
  bound: boolean;
  onFiles: () => void;
  onVideo?: () => void;
  onWorkflow: () => void;
  onSkills: () => void;
  onBrowser: () => void;
}) {
  const { t } = useI18n();
  const points: StartingPoint[] = [
    ...(onVideo ? [{ id: "video", title: "video.title", description: "home.videoDesc", action: "home.videoAction",
      steps: [Images, Timer, Film], onClick: onVideo } satisfies StartingPoint] : []),
    { id: "workflow", title: "home.workflow", description: "home.workflowDesc", action: "home.workflowAction",
      steps: [ListChecks, ShieldCheck, Play], onClick: onWorkflow },
    { id: "skills", title: "nav.skillsTooltip", description: "home.skillsDesc", action: "home.skillsAction",
      steps: [BookOpen, Sparkles], onClick: onSkills },
    { id: "browser", title: "browser.tabName", description: "home.browserDesc", action: "home.browserAction",
      steps: [Globe, MousePointerClick], onClick: onBrowser },
  ];
  return <>
    <section aria-labelledby="home-files-title"
      className="flex items-center gap-4 rounded-lg border border-hairline bg-surface px-4 py-3.5 max-sm:flex-col max-sm:items-stretch">
      <div className="min-w-0 flex-1">
        <h2 id="home-files-title" className="flex items-center gap-2 text-sm font-medium text-ink-primary">
          <FolderOpen className="h-4 w-4 shrink-0" strokeWidth={1.6} aria-hidden="true" />
          {t("home.files")}
        </h2>
        <p className="mt-1 text-xs text-ink-muted">{t(bound ? "home.filesBound" : "home.filesHint")}</p>
      </div>
      <button type="button" onClick={onFiles} className={DARK_BUTTON}>
        {t(bound ? "home.browseFiles" : "home.chooseFolder")}
        <ArrowRight className="h-3.5 w-3.5" strokeWidth={1.8} aria-hidden="true" />
      </button>
    </section>

    <section aria-labelledby="home-can-do" className="mt-7">
      <h2 id="home-can-do" className="flex items-center gap-2 font-display text-xs font-semibold uppercase tracking-[0.12em] text-ink-primary">
        <CornerDownRight className="h-3.5 w-3.5 text-accent-warm" strokeWidth={1.8} aria-hidden="true" />
        {t("home.canDo")}
      </h2>
      <p className="mt-1.5 text-sm text-ink-secondary">{t("home.canDoHint")}</p>
      <div className={cn("mt-4 grid gap-3 max-md:grid-cols-1", points.length === 4 ? "grid-cols-2" : "grid-cols-3")}>
        {points.map((point) => (
          <article key={point.id} data-home-start={point.id}
            className="flex min-w-0 flex-col overflow-hidden rounded-lg border border-hairline bg-surface hover:shadow-card-hover transition-shadow duration-base">
            <div aria-hidden="true" className="flex h-24 items-center justify-center gap-2 bg-sidebar-active max-md:h-16">
              {point.steps.map((Step, index) => (
                <span key={index} className="flex items-center gap-2">
                  {index > 0 && <ArrowRight className="h-3 w-3 text-ink-muted" strokeWidth={1.6} />}
                  <span className="grid h-9 w-9 place-items-center rounded-lg border border-hairline bg-surface text-ink-secondary">
                    <Step className="h-4 w-4" strokeWidth={1.6} />
                  </span>
                </span>
              ))}
            </div>
            <div className="flex flex-1 flex-col p-3.5">
              <h3 className="text-sm font-medium text-ink-primary">{t(point.title)}</h3>
              <p className="mt-1 line-clamp-2 flex-1 text-xs leading-relaxed text-ink-secondary">{t(point.description)}</p>
              <button type="button" onClick={point.onClick} className={cn(DARK_BUTTON, "mt-3 self-start h-7 rounded-full text-xs")}>
                {t(point.action)}
                <ArrowRight className="h-3 w-3" strokeWidth={1.8} aria-hidden="true" />
              </button>
            </div>
          </article>
        ))}
      </div>
    </section>
  </>;
}
