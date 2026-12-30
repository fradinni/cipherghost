import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**", "**/helper/**", "**/vendor/**"] },
  },
  build: {
    target: "es2022",
    chunkSizeWarningLimit: 2000,
    // Flags are loaded on demand as separate files instead of being inlined into the bundle.
    assetsInlineLimit: (file) => (file.includes("/flag-icons/") ? false : undefined),
  },
});
