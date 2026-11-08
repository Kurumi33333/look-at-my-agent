/** @type {import("tailwindcss").Config} */
export default {
  darkMode: ["class"],
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      colors: {
        canvas: "#f5f6f8",
        surface: "#ffffff",
        ink: "#20252e",
        muted: "#707986",
        stroke: "#e6e9ee",
        action: "#446ce6",
        "status-working": "#299667",
        "status-waiting": "#bf8734",
        "status-failed": "#cc545b",
        "status-idle": "#86919e",
      },
      borderRadius: { lg: "12px", md: "8px" },
    },
  },
  plugins: [],
};
