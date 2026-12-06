import { cn } from "@/ui/utils";

export interface BrandMarkProps {
  size?: number;
  showWordmark?: boolean;
  inverted?: boolean;
  className?: string;
}

/**
 * L5 Terminal Cursor (`n_`) geometric brand mark for noexp.
 * Uses current text ink for the archway `n` and active theme accent for `_`.
 */
export function BrandMark({
  size = 18,
  showWordmark = false,
  inverted = false,
  className,
}: BrandMarkProps) {
  return (
    <span
      className={cn("inline-flex items-center gap-1.5 select-none shrink-0", className)}
    >
      <svg
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="none"
        aria-hidden="true"
        className="shrink-0"
      >
        <path
          d="M4.5 18V8.5c0-1.8 1.5-3 3.5-3s3.5 1.2 3.5 3V18"
          stroke="currentColor"
          strokeWidth="2.1"
          strokeLinecap="square"
          className={inverted ? "text-white" : "text-ink-primary"}
        />
        <path
          d="M14.5 18h5.5"
          stroke="currentColor"
          strokeWidth="2.4"
          strokeLinecap="square"
          className={inverted ? "text-white/90" : "text-accent-warm"}
        />
      </svg>
      {showWordmark && (
        <span className="text-[14px] font-semibold tracking-[-0.03em] text-ink-primary leading-none">
          noexp
        </span>
      )}
    </span>
  );
}
