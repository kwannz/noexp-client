export interface ScrollableElementLike {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

export interface AutoFollowScrollOptions {
  thresholdPx?: number;
  onAutoFollowChange: (autoFollow: boolean) => void;
  onScrollTopChange: (scrollTop: number) => void;
}

const DEFAULT_AUTO_FOLLOW_THRESHOLD_PX = 72;

/**
 * Zero-re-render auto-follow scroll controller (M13 #11).
 * While sticky at the bottom (`autoFollow === true`), streaming chunks directly
 * mutate `el.scrollTop = el.scrollHeight` via ref without triggering React state
 * updates (`scrollTop` or `autoFollow`). Scrolling up past the threshold immediately
 * pauses auto-follow and hands control back to virtualized scroll state.
 */
export function createAutoFollowScrollController({
  thresholdPx = DEFAULT_AUTO_FOLLOW_THRESHOLD_PX,
  onAutoFollowChange,
  onScrollTopChange,
}: AutoFollowScrollOptions) {
  let autoFollow = true;
  let lastReportedScrollTop = 0;

  const setAutoFollowState = (next: boolean) => {
    if (autoFollow === next) return;
    autoFollow = next;
    onAutoFollowChange(next);
  };

  return {
    isAutoFollowing(): boolean {
      return autoFollow;
    },

    followIfActive(el: ScrollableElementLike | null): boolean {
      if (!autoFollow || !el) return false;
      el.scrollTop = el.scrollHeight;
      return true;
    },

    handleScroll(el: ScrollableElementLike | null): void {
      if (!el) return;
      const distanceFromBottom =
        el.scrollHeight - el.scrollTop - el.clientHeight;
      const nearBottom = distanceFromBottom < thresholdPx;

      if (autoFollow) {
        if (nearBottom) {
          // Stay pinned to bottom with ZERO React state updates.
          return;
        }
        // User scrolled up away from bottom -> immediately pause auto-follow.
        setAutoFollowState(false);
        lastReportedScrollTop = el.scrollTop;
        onScrollTopChange(el.scrollTop);
        return;
      }

      if (nearBottom) {
        setAutoFollowState(true);
        return;
      }

      if (el.scrollTop !== lastReportedScrollTop) {
        lastReportedScrollTop = el.scrollTop;
        onScrollTopChange(el.scrollTop);
      }
    },

    jumpToLatest(el: ScrollableElementLike | null): void {
      setAutoFollowState(true);
      if (el) {
        el.scrollTop = el.scrollHeight;
      }
    },

    pauseForLocate(offset: number, el: ScrollableElementLike | null): void {
      setAutoFollowState(false);
      if (el) {
        el.scrollTop = offset;
      }
      lastReportedScrollTop = offset;
      onScrollTopChange(offset);
    },

    resetForConversation(): void {
      setAutoFollowState(true);
      lastReportedScrollTop = 0;
    },
  };
}
