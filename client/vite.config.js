import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  // Keep sound packs as normal Vite assets for development and packaged builds.
  assetsInclude: ["resources/sounds/**/*.wav"],
  server: { host: "127.0.0.1", port: 1420, strictPort: true },
});
