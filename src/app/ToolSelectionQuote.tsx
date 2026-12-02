import { useEffect, useRef, useState } from "react";
import { Quote } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { formatQuote } from "@/core/quote";
import { Button } from "@/ui/primitives";

/**
 * Tool panes mark quotable output with `data-quote-origin` (where it came from) and
 * `data-quote-owner` (the task that produced it). A text selection inside such an element of
 * this workspace panel, owned by `owner`, can be added to that task's draft.
 */
export function ToolSelectionQuote({ owner, onQuote }: { owner: string; onQuote: (quote: string) => void }) {
  const { t } = useI18n();
  const footer = useRef<HTMLDivElement>(null);
  const [quote, setQuote] = useState("");
  useEffect(() => {
    const capture = () => {
      const selection = window.getSelection();
      const range = selection?.rangeCount ? selection.getRangeAt(0) : null;
      const node = range?.commonAncestorContainer;
      const element = node instanceof Element ? node : node?.parentElement;
      const source = element?.closest<HTMLElement>("[data-quote-origin]");
      const text = selection?.toString().trim();
      const panel = footer.current?.closest("[data-workbench]");
      if (!text || !source?.dataset.quoteOrigin || !panel?.contains(source) || source.dataset.quoteOwner !== owner
        || source.closest('[inert],[aria-hidden="true"]')) {
        setQuote("");
        return;
      }
      setQuote(formatQuote(source.dataset.quoteOrigin, text));
    };
    capture();
    document.addEventListener("selectionchange", capture);
    return () => document.removeEventListener("selectionchange", capture);
  }, [owner]);
  return <div ref={footer}>{quote && <div className="border-t border-hairline px-3 py-2">
    <Button size="sm" variant="accent" onMouseDown={(event) => event.preventDefault()} onClick={() => {
      onQuote(quote);
      window.getSelection()?.removeAllRanges();
      setQuote("");
    }}><Quote className="h-3.5 w-3.5" />{t("files.quoteSelection")}</Button>
  </div>}</div>;
}
