import type { ComputerControlPayload } from "@/core/bindings";

/** Desktop operations in flight, from `computer:control` start/end events. */
export interface ComputerControlState {
  active: number;
  current: ComputerControlPayload | null;
}

export const IDLE_COMPUTER_CONTROL: ComputerControlState = { active: 0, current: null };

/** Each operation announces its start and its end once; the latest start labels the banner. */
export function applyComputerControlEvent(
  state: ComputerControlState,
  event: ComputerControlPayload,
): ComputerControlState {
  if (event.active) return { active: state.active + 1, current: event };
  const active = state.active > 0 ? state.active - 1 : 0;
  return { active, current: active === 0 ? null : state.current };
}

/** The key combination the desktop shell registers for the global stop. */
export const STOP_SHORTCUT_LABEL = "Ctrl+Alt+Shift+Esc";
