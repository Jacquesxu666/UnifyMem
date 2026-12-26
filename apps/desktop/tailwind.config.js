/** @type {import('tailwindcss').Config} */
const rgb = (name) => `rgb(var(--c-${name}) / <alpha-value>)`;

export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  darkMode: "class",
  theme: {
    extend: {
      colors: {
        canvas: rgb("canvas"),
        surface: rgb("surface"),
        "surface-2": rgb("surface-2"),
        "surface-3": rgb("surface-3"),
        sidebar: "var(--sidebar)",
        fill: "var(--fill)",
        "fill-2": "var(--fill-2)",
        label: rgb("label"),
        "label-2": rgb("label-2"),
        "label-3": rgb("label-3"),
        separator: "var(--separator)",
        "separator-strong": "var(--separator-strong)",
        accent: rgb("accent"),
        success: rgb("success"),
        warning: rgb("warning"),
        danger: rgb("danger"),
        purple: rgb("purple"),
        teal: rgb("teal"),
        indigo: rgb("indigo"),
      },
      fontFamily: {
        sans: [
          "-apple-system",
          "BlinkMacSystemFont",
          "SF Pro Text",
          "SF Pro Display",
          "Helvetica Neue",
          "system-ui",
          "sans-serif",
        ],
        mono: ["SF Mono", "ui-monospace", "SFMono-Regular", "Menlo", "monospace"],
      },
      fontSize: {
        largetitle: ["26px", { lineHeight: "32px", fontWeight: "600", letterSpacing: "-0.02em" }],
        title2: ["20px", { lineHeight: "26px", fontWeight: "600", letterSpacing: "-0.01em" }],
        title3: ["15px", { lineHeight: "20px", fontWeight: "600" }],
        headline: ["13px", { lineHeight: "18px", fontWeight: "600" }],
        body: ["13px", { lineHeight: "18px" }],
        callout: ["12px", { lineHeight: "16px" }],
        caption: ["11px", { lineHeight: "14px" }],
        footnote: ["10px", { lineHeight: "13px" }],
      },
      borderRadius: {
        card: "12px",
        control: "8px",
      },
      boxShadow: {
        card: "var(--shadow-card)",
        control: "var(--shadow-control)",
        popover: "var(--shadow-popover)",
        sheet: "var(--shadow-sheet)",
      },
      transitionTimingFunction: {
        apple: "cubic-bezier(0.25, 0.1, 0.25, 1)",
      },
      keyframes: {
        "fade-in": { from: { opacity: "0" }, to: { opacity: "1" } },
        "sheet-in": {
          from: { opacity: "0", transform: "translateY(-8px) scale(0.98)" },
          to: { opacity: "1", transform: "translateY(0) scale(1)" },
        },
        "toast-in": {
          from: { opacity: "0", transform: "translateY(8px)" },
          to: { opacity: "1", transform: "translateY(0)" },
        },
        shimmer: { "0%": { opacity: "0.55" }, "50%": { opacity: "1" }, "100%": { opacity: "0.55" } },
      },
      animation: {
        "fade-in": "fade-in 140ms ease-out",
        "sheet-in": "sheet-in 180ms cubic-bezier(0.25, 0.1, 0.25, 1)",
        "toast-in": "toast-in 200ms cubic-bezier(0.25, 0.1, 0.25, 1)",
        shimmer: "shimmer 1.4s ease-in-out infinite",
      },
    },
  },
  plugins: [],
};
