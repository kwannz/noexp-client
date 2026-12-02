// Shared motion vocabulary. Every duration comes from the --dur-* tokens in
// src/index.css; components name the properties they animate (never
// `transition-all`, which also animates layout properties such as width and
// padding and is rejected by `pnpm check`).

/** Press and hover feedback for buttons, chips and selectable rows: colors, opacity and the press scale. */
export const PRESS_TRANSITION =
  "transition-[background-color,border-color,color,opacity,transform]";
