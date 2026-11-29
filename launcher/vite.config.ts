import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  // Two pages: the launcher and the window shown while the game starts.
  build: {
    rollupOptions: {
      input: { main: "index.html", splash: "splash.html" },
    },
  },
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ["**/src-tauri/target/**", "**/src-tauri/gen/**"],
    },
  },
});
