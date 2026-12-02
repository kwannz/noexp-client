import type { Config } from "tailwindcss";

export default {
  darkMode: "class",
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        sidebar: "rgb(var(--bg-sidebar-rgb) / <alpha-value>)",
        canvas: "rgb(var(--bg-canvas-rgb) / <alpha-value>)",
        surface: "rgb(var(--bg-surface-rgb) / <alpha-value>)",
        elevated: "rgb(var(--bg-elevated-rgb) / <alpha-value>)",
        subtle: "var(--bg-subtle)",
        hairline: "var(--border-hairline)",
        strong: "var(--border-strong)",
        "danger-surface": "rgb(var(--bg-danger-surface-rgb) / <alpha-value>)",
        ink: {
          primary: "rgb(var(--text-primary-rgb) / <alpha-value>)",
          secondary: "rgb(var(--text-secondary-rgb) / <alpha-value>)",
          muted: "rgb(var(--text-muted-rgb) / <alpha-value>)",
        },
        accent: {
          warm: "rgb(var(--accent-warm-rgb) / <alpha-value>)",
          "warm-ink": "rgb(var(--accent-warm-ink-rgb) / <alpha-value>)",
          cool: "rgb(var(--accent-cool-rgb) / <alpha-value>)",
          emerald: "rgb(var(--accent-emerald-rgb) / <alpha-value>)",
          rose: "rgb(var(--accent-rose-rgb) / <alpha-value>)",
        },
      },
      fontFamily: {
        sans: [
          "Instrument Sans",
          "Inter",
          "-apple-system",
          "BlinkMacSystemFont",
          "SF Pro Text",
          "Segoe UI",
          "Roboto",
          "sans-serif",
        ],
        mono: [
          "JetBrains Mono",
          "SF Mono",
          "Fira Code",
          "ui-monospace",
          "SFMono-Regular",
          "Menlo",
          "monospace",
        ],
      },
      boxShadow: {
        composer: "var(--shadow-composer)",
        popover: "var(--shadow-popover)",
      },
      // Motion scale: the only durations UI code may use, bound to the
      // --dur-* tokens in src/index.css. DEFAULT replaces Tailwind's built-in
      // 150ms that `transition` / `transition-colors` carry without a
      // duration class, so those land on the same scale.
      transitionDuration: {
        DEFAULT: "var(--dur-fast)",
        fast: "var(--dur-fast)",
        base: "var(--dur-base)",
        panel: "var(--dur-panel)",
      },
      transitionTimingFunction: {
        spring: "var(--ease-spring)",
        "apple-out": "var(--ease-out)",
        "apple-in": "var(--ease-in)",
      },
      keyframes: {
        "breath-glow": {
          "0%, 100%": { opacity: "0.45", transform: "scale(0.92)" },
          "50%": { opacity: "1", transform: "scale(1.12)" },
        },
        "shimmer-slide": {
          "0%": { backgroundPosition: "-200% 0" },
          "100%": { backgroundPosition: "200% 0" },
        },
        "surface-enter": {
          "0%": { opacity: "0", transform: "translateY(8px) scale(0.97)" },
          "100%": { opacity: "1", transform: "translateY(0) scale(1)" },
        },
        "branch-left": {
          "0%": { opacity: "0", transform: "translateX(-8px)" },
          "100%": { opacity: "1", transform: "translateX(0)" },
        },
        "branch-right": {
          "0%": { opacity: "0", transform: "translateX(8px)" },
          "100%": { opacity: "1", transform: "translateX(0)" },
        },
        "icon-morph": {
          "0%": { opacity: "0.4", transform: "scale(0.84)" },
          "100%": { opacity: "1", transform: "scale(1)" },
        },
        "gentle-shake": {
          "0%, 100%": { transform: "translateX(0)" },
          "25%": { transform: "translateX(-3px)" },
          "50%": { transform: "translateX(3px)" },
          "75%": { transform: "translateX(-2px)" },
        },
      },
      animation: {
        // Every animation runs on the --dur-* scale in src/index.css, including
        // Tailwind's built-in spin and pulse, so one token edit retimes the app.
        spin: "spin var(--dur-spin) linear infinite",
        pulse: "pulse var(--dur-pulse) cubic-bezier(0.4, 0, 0.6, 1) infinite",
        "breath-glow": "breath-glow var(--dur-pulse) ease-in-out infinite",
        "shimmer-slide": "shimmer-slide var(--dur-sweep) linear infinite",
        "surface-enter": "surface-enter var(--dur-base) var(--ease-spring) both",
        "branch-left": "branch-left var(--dur-base) var(--ease-out) both",
        "branch-right": "branch-right var(--dur-base) var(--ease-out) both",
        "icon-morph": "icon-morph var(--dur-fast) var(--ease-spring) both",
        "gentle-shake": "gentle-shake var(--dur-panel) var(--ease-out)",
      },
    },
  },
  plugins: [],
} satisfies Config;
