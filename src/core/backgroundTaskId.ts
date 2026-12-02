/**
 * Frontend mirror of kernel `RoutedTaskId` (GOV-004): `BackgroundTaskInfo.taskId` values whose
 * suffix names the owner that runs them. This is the only TypeScript module that reads the prefixes.
 */
export type RoutedTaskKind = "backgroundCommand" | "terminal" | "fanout";

const PREFIXES: ReadonlyArray<readonly [RoutedTaskKind, string]> = [
  ["backgroundCommand", "bgcmd:"],
  ["terminal", "term:"],
  ["fanout", "fanout:"],
];

export function parseRoutedTaskId(taskId: string): { kind: RoutedTaskKind; ownerId: string } | null {
  for (const [kind, prefix] of PREFIXES) {
    if (taskId.startsWith(prefix) && taskId.length > prefix.length) {
      return { kind, ownerId: taskId.slice(prefix.length) };
    }
  }
  return null;
}
