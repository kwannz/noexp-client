import { ArrowUpRight, FolderOpen, Workflow } from "lucide-react";
import type { ConversationTreeView } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import "./workspaceHome.css";

export function showMainWelcome(view: {
  tree: ConversationTreeView | null;
  owner: string | null;
  ready: boolean;
  running: boolean;
  approval: boolean;
  toolsOpen: boolean;
}): boolean {
  const { tree, owner, ready, running, approval, toolsOpen } = view;
  return Boolean(owner && tree && tree.conversation.id === owner && !tree.conversation.parentConversationId
    && ready && !running && !approval && !toolsOpen
    && !tree.conversation.rootMessageId && tree.activePath.length === 0 && tree.interruptedRuns.length === 0);
}

export function WorkspaceHomeActions({ bound, onFiles, onWorkflow }: {
  bound: boolean;
  onFiles: () => void;
  onWorkflow: () => void;
}) {
  const { t } = useI18n();
  return <div className="workspace-home-cards">
    <button type="button" onClick={onFiles}>
      <FolderOpen aria-hidden="true" /><span><strong>{t("home.files")}</strong>
        <small>{t(bound ? "home.browseFiles" : "home.chooseFolder")}</small></span><ArrowUpRight aria-hidden="true" />
    </button>
    <button type="button" onClick={onWorkflow}>
      <Workflow aria-hidden="true" /><span><strong>{t("home.workflow")}</strong>
        <small>{t("home.workflowSteps")}</small></span><ArrowUpRight aria-hidden="true" />
    </button>
  </div>;
}
