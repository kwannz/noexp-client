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
        subtle: "rgb(var(--bg-subtle-rgb) / calc(var(--bg-subtle-alpha) * <alpha-value>))",
        hairline: "rgb(var(--border-hairline-rgb) / calc(var(--border-hairline-alpha) * <alpha-value>))",
        strong: "var(--border-strong)",
        "danger-surface": "rgb(var(--bg-danger-surface-rgb) / <alpha-value>)",
        "sidebar-active": "var(--bg-sidebar-active)",
        "sidebar-hover": "var(--bg-sidebar-hover)",
        primary: {
          DEFAULT: "rgb(var(--primary-rgb) / <alpha-value>)",
          ink: "rgb(var(--primary-ink-rgb) / <alpha-value>)",
        },
        ink: {
          primary: "rgb(var(--text-primary-rgb) / <alpha-value>)",
          secondary: "rgb(var(--text-secondary-rgb) / <alpha-value>)",
          muted: "rgb(var(--text-muted-rgb) / <alpha-value>)",
          sidebar: "var(--text-sidebar)",
          "sidebar-active": "var(--text-sidebar-active)",
        },
        accent: {
          warm: "rgb(var(--accent-warm-rgb) / <alpha-value>)",
          "warm-ink": "rgb(var(--accent-warm-ink-rgb) / <alpha-value>)",
          cool: "rgb(var(--accent-cool-rgb) / <alpha-value>)",
          emerald: "rgb(var(--accent-emerald-rgb) / <alpha-value>)",
          rose: "rgb(var(--accent-rose-rgb) / <alpha-value>)",
        },
      },
      // Font families are the --font-* tokens in src/index.css (bundled OFL variable fonts with
      // CJK fallbacks); `title` is the serif for hero titles, `display` the small-caps label face.
      fontFamily: {
        sans: ["var(--font-sans)"],
        display: ["var(--font-display)"],
        title: ["var(--font-title)"],
        mono: ["var(--font-mono)"],
      },
      fontSize: {
        hero: ["2.5rem", { lineHeight: "1.2", letterSpacing: "-0.01em" }],
        "hero-sm": ["2rem", { lineHeight: "1.2", letterSpacing: "-0.01em" }],
      },
      borderRadius: {
        composer: "1.5rem",
      },
      maxWidth: {
        thread: "42.5rem",
      },
      width: {
        sidebar: "14.5rem",
      },
      boxShadow: {
        composer: "var(--shadow-composer)",
        popover: "var(--shadow-popover)",
        "card-hover": "var(--shadow-card-hover)",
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
