import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// The app loads the built files from its own bundle, by relative paths, with no server:
// `base: "./"` keeps every reference relative. Six pages share the build, each named from this
// folder: the first-run setup (index.html), Settings (settings.html), the progress card
// (card.html), the avatar on it (avatar.html), the blue cursor (cursor.html) and Live mode's
// first-time sheet (live.html).
export default defineConfig({
  plugins: [react(), tailwindcss()],
  base: "./",
  build: {
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: { input: {
        index: "index.html",
        settings: "settings.html",
        card: "card.html",
        avatar: "avatar.html",
        cursor: "cursor.html",
        live: "live.html",
      }, },
  },
});
