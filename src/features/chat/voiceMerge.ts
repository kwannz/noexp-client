export interface SpeechResultItemLike {
  isFinal?: boolean;
  readonly [index: number]: { transcript: string } | undefined;
}

export interface ActiveInterimSpan {
  start: number;
  end: number;
  text: string;
}

export interface VoiceMergeState {
  committedCount: number;
  activeInterim: ActiveInterimSpan | null;
}

export function createVoiceMergeState(): VoiceMergeState {
  return {
    committedCount: 0,
    activeInterim: null,
  };
}

function findNearestOccurrence(
  haystack: string,
  needle: string,
  preferredStart: number,
): number {
  if (!needle) return -1;
  if (
    preferredStart >= 0 &&
    haystack.slice(preferredStart, preferredStart + needle.length) === needle
  ) {
    return preferredStart;
  }
  let bestIndex = -1;
  let bestDistance = Number.POSITIVE_INFINITY;
  let searchFrom = 0;
  while (searchFrom <= haystack.length) {
    const idx = haystack.indexOf(needle, searchFrom);
    if (idx === -1) break;
    const dist = Math.abs(idx - preferredStart);
    if (dist < bestDistance) {
      bestDistance = dist;
      bestIndex = idx;
    }
    searchFrom = idx + 1;
  }
  return bestIndex;
}

/**
 * Incrementally merges Web Speech API results into the live textarea value
 * without clobbering manual edits typed before, during, or after dictation (D-09).
 */
export function mergeVoiceRecognitionResults(
  currentValue: string,
  results: ArrayLike<SpeechResultItemLike>,
  state: VoiceMergeState,
): { nextValue: string; nextState: VoiceMergeState } {
  let nextCommittedCount = Math.min(state.committedCount, results.length);
  const finalParts: string[] = [];
  const interimParts: string[] = [];

  for (let i = nextCommittedCount; i < results.length; i++) {
    const item = results[i];
    const text = (item?.[0]?.transcript ?? "").trim();
    if (item?.isFinal) {
      if (text) finalParts.push(text);
      nextCommittedCount = i + 1;
    } else {
      if (text) interimParts.push(text);
    }
  }

  const finalText = finalParts.join(" ").trim();
  const interimText = interimParts.join(" ").trim();
  const combined = [finalText, interimText].filter(Boolean).join(" ").trim();

  if (!combined) {
    return {
      nextValue: currentValue,
      nextState: {
        committedCount: nextCommittedCount,
        activeInterim: interimText ? state.activeInterim : null,
      },
    };
  }

  // Try replacing ONLY the previously inserted interim span so manual edits
  // elsewhere in the textarea remain untouched.
  if (state.activeInterim) {
    const foundStart = findNearestOccurrence(
      currentValue,
      state.activeInterim.text,
      state.activeInterim.start,
    );
    if (foundStart !== -1) {
      const foundEnd = foundStart + state.activeInterim.text.length;
      const nextValue =
        currentValue.slice(0, foundStart) +
        combined +
        currentValue.slice(foundEnd);
      const interimStart = finalText
        ? foundStart + finalText.length + (interimText ? 1 : 0)
        : foundStart;
      return {
        nextValue,
        nextState: {
          committedCount: nextCommittedCount,
          activeInterim: interimText
            ? {
                start: interimStart,
                end: interimStart + interimText.length,
                text: interimText,
              }
            : null,
        },
      };
    }
  }

  // Otherwise append cleanly at the end without overwriting any manual edits.
  const needsSpace =
    currentValue.length > 0 && !/\s$/.test(currentValue);
  const insertOffset = currentValue.length + (needsSpace ? 1 : 0);
  const nextValue = `${currentValue}${needsSpace ? " " : ""}${combined}`;
  const interimStart = finalText
    ? insertOffset + finalText.length + (interimText ? 1 : 0)
    : insertOffset;

  return {
    nextValue,
    nextState: {
      committedCount: nextCommittedCount,
      activeInterim: interimText
        ? {
            start: interimStart,
            end: interimStart + interimText.length,
            text: interimText,
          }
        : null,
    },
  };
}
