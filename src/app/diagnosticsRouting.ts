/**
 * 职责：独立反馈抽屉与 Settings -> Developer 诊断轨迹的入口路由。
 * 边界与依赖：仅组合 layout/run/diagnostics/feedback 状态库，不持有 UI。
 * 核心不变量：所有上报入口先打开反馈抽屉；一键上报携带完整上下文并回调结果。
 */
import type { ErrorHotspot, FeedbackReport } from "@/core/bindings";
import { buildFeedbackPrefill, type ReportContext, type ThreePartErrorView } from "@/core/errors";
import { useLayoutStore } from "@/core/layoutStore";
import { useRunStore } from "@/core/runStore";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { useFeedbackStore, type FeedbackErrorPrefill } from "@/features/feedback/store";

function openFeedbackDrawer() {
  const layout = useLayoutStore.getState();
  layout.collapseCompactSidebar();
  layout.openDrawer("feedback");
}

function ownerForRun(runId: string | null): string | null {
  if (!runId) return null;
  return useRunStore.getState().runs[runId]?.conversationId
    ?? useDiagnosticsStore.getState().events.find((event) => event.runId === runId)?.conversationId
    ?? null;
}

function errorCodeTags(code: string): string[] {
  const prefix = code.split("-")[0]?.trim().toLowerCase();
  return prefix ? [prefix] : [];
}

/** Opens the trace for a run (or the latest one when `runId` is null). */
export function inspectRun(runId?: string | null, conversationId?: string | null) {
  const layout = useLayoutStore.getState();
  layout.collapseCompactSidebar();
  layout.openSettingsSection("developer", "trace");
  void useDiagnosticsStore.getState().loadForRun(runId, conversationId);
}

export function reportErrorView(view: ThreePartErrorView) {
  const owner = ownerForRun(view.runId);
  openFeedbackDrawer();
  void useFeedbackStore.getState().prepareFromError(buildFeedbackPrefill(view, view.runId, owner));
}

export async function quickReportErrorView(
  view: ThreePartErrorView,
  opts?: { accountEmail?: string | null; onDone?: (report: FeedbackReport) => void },
): Promise<FeedbackReport | null> {
  const owner = ownerForRun(view.runId);
  const prefill = buildFeedbackPrefill(view, view.runId, owner);
  openFeedbackDrawer();
  const report = await useFeedbackStore.getState().quickReportAndUpload({
    title: prefill.title,
    description: prefill.description,
    errorCode: prefill.errorCode,
    sourceFile: prefill.sourceFile,
    sourceLine: prefill.sourceLine,
    modulePath: prefill.modulePath,
    runId: prefill.runId,
    conversationId: prefill.conversationId,
    tags: errorCodeTags(prefill.errorCode),
    summary: view.summary,
    nextStep: view.nextStep,
    diagnosticText: view.diagnosticText,
    contactEmail: opts?.accountEmail ?? null,
    fallbackTitle: view.summary,
  });
  if (report) opts?.onDone?.(report);
  return report;
}

export function reportFromDiagnostics(prefill: ReportContext) {
  openFeedbackDrawer();
  void useFeedbackStore.getState().prepareFromError({
    title: prefill.errorCode ? `[${prefill.errorCode}]` : "",
    ...prefill,
  });
}

export async function quickReportFromDiagnostics(
  prefill: FeedbackErrorPrefill,
  opts?: { accountEmail?: string | null; onDone?: (report: FeedbackReport) => void },
): Promise<FeedbackReport | null> {
  openFeedbackDrawer();
  const report = await useFeedbackStore.getState().quickReportAndUpload({
    title: prefill.title,
    description: prefill.description,
    errorCode: prefill.errorCode,
    sourceFile: prefill.sourceFile,
    sourceLine: prefill.sourceLine,
    modulePath: prefill.modulePath,
    runId: prefill.runId,
    conversationId: prefill.conversationId,
    tags: prefill.tags ?? [],
    summary: prefill.title ?? null,
    nextStep: null,
    diagnosticText: null,
    contactEmail: opts?.accountEmail ?? null,
    fallbackTitle: prefill.title?.trim() || undefined,
  });
  if (report) opts?.onDone?.(report);
  return report;
}

export function reportHotspot(hotspot: ErrorHotspot) {
  openFeedbackDrawer();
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

export async function quickReportHotspot(
  hotspot: ErrorHotspot,
  opts?: { accountEmail?: string | null; onDone?: (report: FeedbackReport) => void },
): Promise<FeedbackReport | null> {
  const loc = hotspot.sourceFile
    ? `${hotspot.sourceFile}${hotspot.sourceLine ? `:${hotspot.sourceLine}` : ""}`
    : (hotspot.modulePath ?? "");
  const title = `[${hotspot.errorCode}]${loc ? ` (${loc})` : ""}`;
  const summary = `Hotspot ${hotspot.errorCode}${loc ? ` at ${loc}` : ""}`;
  openFeedbackDrawer();
  const report = await useFeedbackStore.getState().quickReportAndUpload({
    title,
    description: `${summary} — ${hotspot.count} occurrences, last seen ${hotspot.lastSeenAt}`,
    errorCode: hotspot.errorCode,
    sourceFile: hotspot.sourceFile ?? null,
    sourceLine: hotspot.sourceLine ?? null,
    modulePath: hotspot.modulePath ?? null,
    runId: null,
    conversationId: null,
    tags: ["hotspot"],
    summary,
    nextStep: null,
    diagnosticText: `count=${hotspot.count}\nlastSeenAt=${hotspot.lastSeenAt}`,
    contactEmail: opts?.accountEmail ?? null,
    fallbackTitle: title,
  });
  if (report) opts?.onDone?.(report);
  return report;
}

export function inspectHotspot(_hotspot: ErrorHotspot) {
  inspectRun(null, null);
}

export function openFeedbackInbox() {
  openFeedbackDrawer();
  void useFeedbackStore.getState().prepareInbox();
}
