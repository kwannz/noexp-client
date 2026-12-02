/**
 * UI-04: the ways into the Diagnostics drawer at a specific place (a run's trace, a prefilled
 * report, the feedback inbox). Plain store actions, so the drawer, the error toast and the
 * task drawer call them directly instead of receiving them from App.
 */
import type { ErrorHotspot } from "@/core/bindings";
import { buildFeedbackPrefill, type ReportContext, type ThreePartErrorView } from "@/core/errors";
import { useLayoutStore } from "@/core/layoutStore";
import { useRunStore } from "@/core/runStore";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { useFeedbackStore } from "@/features/feedback/store";

/** Opens the trace for a run (or the latest one when `runId` is null). */
export function inspectRun(runId?: string | null, conversationId?: string | null) {
  const layout = useLayoutStore.getState();
  layout.collapseCompactSidebar();
  layout.openDiagnosticsTab("trace");
  void useDiagnosticsStore.getState().loadForRun(runId, conversationId);
}

export function reportErrorView(view: ThreePartErrorView) {
  const owner = view.runId ? useRunStore.getState().runs[view.runId]?.conversationId
    ?? useDiagnosticsStore.getState().events.find((event) => event.runId === view.runId)?.conversationId : null;
  useLayoutStore.getState().openDiagnosticsTab("feedback");
  void useFeedbackStore.getState().prepareFromError(buildFeedbackPrefill(view, view.runId, owner));
}

export function reportFromDiagnostics(prefill: ReportContext) {
  useLayoutStore.getState().openDiagnosticsTab("feedback");
  void useFeedbackStore.getState().prepareFromError({
    title: prefill.errorCode ? `[${prefill.errorCode}]` : "",
    ...prefill,
  });
}

export function reportHotspot(hotspot: ErrorHotspot) {
  useLayoutStore.getState().openDiagnosticsTab("feedback");
  const loc = hotspot.sourceFile
    ? `${hotspot.sourceFile}${hotspot.sourceLine ? `:${hotspot.sourceLine}` : ""}`
    : (hotspot.modulePath ?? "");
  void useFeedbackStore.getState().prepareFromError({
    title: `[${hotspot.errorCode}]${loc ? ` (${loc})` : ""}`,
    errorCode: hotspot.errorCode,
    sourceFile: hotspot.sourceFile ?? null,
    sourceLine: hotspot.sourceLine ?? null,
    modulePath: hotspot.modulePath ?? null,
    tags: ["hotspot"],
  });
}

export function inspectHotspot(_hotspot: ErrorHotspot) {
  useLayoutStore.getState().openDiagnosticsTab("trace");
  void useDiagnosticsStore.getState().loadForRun(null);
}

export function openFeedbackInbox() {
  useLayoutStore.getState().openDiagnosticsTab("feedback");
  void useFeedbackStore.getState().prepareInbox();
}
