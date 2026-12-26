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
          "SF Pro Display",
          "SF Pro Text",
          "PingFang SC",
          "Helvetica Neue",
          "system-ui",
          "sans-serif",
        ],
        mono: ["SF Mono", "ui-monospace", "SFMono-Regular", "Menlo", "monospace"],
      },
      borderRadius: {
        card: "16px",
        control: "10px",
      },
      boxShadow: {
        card: "var(--shadow-card)",
        control: "var(--shadow-control)",
        popover: "var(--shadow-popover)",
        sheet: "var(--shadow-sheet)",
        window: "var(--shadow-window)",
      },
      transitionTimingFunction: {
        apple: "cubic-bezier(0.25, 0.1, 0.25, 1)",
      },
      keyframes: {
        "fade-in": { from: { opacity: "0" }, to: { opacity: "1" } },
        "sheet-in": {
          from: { opacity: "0", transform: "translateY(10px) scale(0.985)" },
          to: { opacity: "1", transform: "translateY(0) scale(1)" },
        },
      },
      animation: {
        "fade-in": "fade-in 180ms ease-out",
        "sheet-in": "sheet-in 220ms cubic-bezier(0.25, 0.1, 0.25, 1)",
      },
    },
  },
  plugins: [],
};
