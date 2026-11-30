interface TurnCheckpoint {
  turn: number;
  committedContent: string;
  committedReasoning: string | null;
}

export interface AttemptResetInput {
  messageId: string;
  turn: number;
  attempt: number;
  currentContent: string;
  currentReasoning: string | null;
}

export interface AttemptRollbackTracker {
  checkpointCommitted: (
    messageId: string,
    turn: number | null,
    content: string,
    reasoning: string | null,
  ) => void;
  applyAttemptReset: (input: AttemptResetInput) => {
    content: string;
    reasoning: string | null;
  };
  clear: (messageId: string) => void;
  clearAll: () => void;
}

/**
 * Tracks committed multi-turn text per streaming assistant message so
 * `harness:attempt_reset` rolls back ONLY the failed retry attempt's partial
 * delta without wiping earlier completed turns in a tool loop (R-04).
 */
export function createAttemptRollbackTracker(): AttemptRollbackTracker {
  const checkpoints = new Map<string, TurnCheckpoint>();

  return {
    checkpointCommitted(messageId, turn, content, reasoning) {
      const prev = checkpoints.get(messageId);
      const nextTurn =
        typeof turn === "number" && turn > 0
          ? turn
          : (prev?.turn ?? 1);
      checkpoints.set(messageId, {
        turn: nextTurn,
        committedContent: content,
        committedReasoning: reasoning,
      });
    },

    applyAttemptReset({
      messageId,
      turn,
      attempt,
      currentContent,
      currentReasoning,
    }) {
      const existing = checkpoints.get(messageId);

      // Fresh attempt #1 on a new turn establishes the committed baseline
      if (attempt <= 1) {
        const baseline: TurnCheckpoint = {
          turn,
          committedContent: currentContent,
          committedReasoning: currentReasoning,
        };
        checkpoints.set(messageId, baseline);
        return {
          content: baseline.committedContent,
          reasoning: baseline.committedReasoning,
        };
      }

      if (!existing) {
        // First retry on Turn 1 with no prior committed turns -> roll back to empty
        const emptyReasoning = currentReasoning !== null ? "" : null;
        checkpoints.set(messageId, {
          turn,
          committedContent: "",
          committedReasoning: emptyReasoning,
        });
        return { content: "", reasoning: emptyReasoning };
      }

      // Preserve committed prefix from prior completed turns and discard only the failed attempt's tail
      const rolledReasoning =
        existing.committedReasoning !== null
          ? existing.committedReasoning
          : currentReasoning !== null
            ? ""
            : null;
      checkpoints.set(messageId, {
        turn,
        committedContent: existing.committedContent,
        committedReasoning: rolledReasoning,
      });
      return {
        content: existing.committedContent,
        reasoning: rolledReasoning,
      };
    },

    clear(messageId) {
      checkpoints.delete(messageId);
    },

    clearAll() {
      checkpoints.clear();
    },
  };
}
