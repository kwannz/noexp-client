/**
 * Prevents blur-after-Escape or blur-after-Enter from accidentally committing
 * or double-committing an inline conversation rename in the sidebar.
 */
export interface RenameGuard {
  begin: () => void;
  cancel: () => void;
  commitIfActive: (
    id: string,
    rawTitle: string,
    onCommit: (id: string, cleanTitle: string) => void,
  ) => boolean;
}

export function createRenameGuard(): RenameGuard {
  let settled = true;

  return {
    begin() {
      settled = false;
    },
    cancel() {
      settled = true;
    },
    commitIfActive(id, rawTitle, onCommit) {
      if (settled) return false;
      settled = true;
      const clean = rawTitle.trim();
      if (clean) {
        onCommit(id, clean);
        return true;
      }
      return false;
    },
  };
}
