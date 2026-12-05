/**
 * 职责：基于实时 `run_diagnose`、`get_computer_status` 与工作区状态推导本机四项能力就绪度（`GTM-01` / `GTM-02`）。
 * 边界与依赖：归属 `src/core/account/`，仅依赖 `@/core/{bindings,errors,log,transport}`，零 `src/features/*` 引用。
 * 核心不变量/约束：严禁硬编码或伪造 `ready`；任何探针缺失、未绑定或报错均如实映射为 `missing` 或 `permission_required`。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ComputerStatus, DiagnoseReport, HealthCheckItem, WorkspaceStatus } from "@/core/bindings";
import { parseAppError } from "@/core/errors";
import { logWarn } from "@/core/log";
import { ipc, isTauriRuntime } from "@/core/transport";

export type CapabilityId = "ego" | "computer" | "ssh" | "git";
export type CapabilityState = "ready" | "missing" | "permission_required";

export interface CapabilityReadinessItem {
  id: CapabilityId;
  state: CapabilityState;
  detail: string | null;
}

export interface CapabilityReadinessInputs {
  diagnose: DiagnoseReport | null;
  diagnoseError?: unknown;
  computer: ComputerStatus | null;
  computerError?: unknown;
  workspace?: WorkspaceStatus | null;
  workspaceError?: unknown;
}

function isPermissionFailure(code?: string | null, text?: string | null): boolean {
  const c = (code ?? "").toUpperCase();
  if (c === "BRW-051" || c === "CMP-040") return true;
  return /permission denied|eacces|eperm|onboarding|accessibility/i.test(text ?? "");
}

function fromProbe(id: CapabilityId, item: HealthCheckItem | undefined, fallback: string | null): CapabilityReadinessItem {
  if (!item) return { id, state: "missing", detail: fallback };
  if (item.status === "ok") return { id, state: "ready", detail: item.message || null };
  return { id, state: isPermissionFailure(item.errorCode, item.message) ? "permission_required" : "missing", detail: item.message || fallback };
}

function fromComputer(computer: ComputerStatus | null, computerError: unknown): CapabilityReadinessItem {
  if (!computer) {
    const err = computerError != null ? parseAppError(computerError) : null;
    return { id: "computer", state: err && isPermissionFailure(err.code, err.message) ? "permission_required" : "missing", detail: err?.message ?? null };
  }
  const { accessibility, screenRecording, automation } = computer.permissions;
  const permDenied = accessibility === "denied" || screenRecording === "denied" || automation === "denied";
  const hasBin = Boolean(computer.binaryPath?.trim());
  if (permDenied && (hasBin || computer.available)) return { id: "computer", state: "permission_required", detail: computer.detail ?? null };
  if (computer.available) return { id: "computer", state: "ready", detail: computer.version ? `cua-driver ${computer.version}` : computer.binaryPath ?? null };
  return { id: "computer", state: hasBin && isPermissionFailure(null, computer.detail) ? "permission_required" : "missing", detail: computer.detail ?? null };
}

export function deriveCapabilityReadiness(inputs: CapabilityReadinessInputs): CapabilityReadinessItem[] {
  const fallback = inputs.diagnoseError != null ? parseAppError(inputs.diagnoseError).message : null;
  const bySub = new Map((inputs.diagnose?.items ?? []).map((item) => [item.subsystem, item]));
  const gitProbe = bySub.get("git") ?? bySub.get("workspace_git");
  let git: CapabilityReadinessItem;
  if (gitProbe) {
    git = fromProbe("git", gitProbe, fallback);
  } else if (inputs.workspaceError != null) {
    const err = parseAppError(inputs.workspaceError);
    git = { id: "git", state: isPermissionFailure(err.code, err.message) ? "permission_required" : "missing", detail: err.message || fallback };
  } else if (inputs.workspace?.rootPath.trim()) {
    const detail = inputs.workspace.isGitRepo && inputs.workspace.branch ? `${inputs.workspace.branch} · ${inputs.workspace.rootPath}` : inputs.workspace.rootPath;
    git = { id: "git", state: "ready", detail };
  } else {
    git = { id: "git", state: "missing", detail: null };
  }
  return [fromProbe("ego", bySub.get("browser"), fallback), fromComputer(inputs.computer, inputs.computerError), fromProbe("ssh", bySub.get("ssh"), fallback), git];
}

export function useCapabilityReadiness(enabled: boolean, workspace: WorkspaceStatus | null = null, workspaceError: unknown = null) {
  const [probe, setProbe] = useState<{ loading: boolean; diagnose: DiagnoseReport | null; diagnoseError: unknown; computer: ComputerStatus | null; computerError: unknown }>(
    { loading: false, diagnose: null, diagnoseError: null, computer: null, computerError: null },
  );
  const genRef = useRef(0);
  const recheck = useCallback(async () => {
    const gen = ++genRef.current;
    setProbe((p) => ({ ...p, loading: true }));
    const [diag, comp] = await Promise.allSettled([ipc.runDiagnose(), isTauriRuntime() ? ipc.getComputerStatus() : Promise.resolve(null)]);
    if (gen !== genRef.current) return;
    if (diag.status === "rejected") logWarn("readiness", "diagnose_probe_failed", diag.reason);
    if (comp.status === "rejected") logWarn("readiness", "computer_probe_failed", comp.reason);
    setProbe({
      loading: false,
      diagnose: diag.status === "fulfilled" ? diag.value : null, diagnoseError: diag.status === "rejected" ? diag.reason : null,
      computer: comp.status === "fulfilled" ? comp.value : null, computerError: comp.status === "rejected" ? comp.reason : null,
    });
  }, []);
  useEffect(() => {
    if (!enabled) return () => { ++genRef.current; };
    void recheck();
    return () => { ++genRef.current; };
  }, [enabled, recheck]);
  const items = useMemo(() => deriveCapabilityReadiness({ ...probe, workspace, workspaceError }), [probe, workspace, workspaceError]);
  return { items, loading: probe.loading, probed: probe.diagnose !== null || probe.diagnoseError !== null, recheck };
}
