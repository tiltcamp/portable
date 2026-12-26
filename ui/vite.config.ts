import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

const server = "http://127.0.0.1:7678";

export default defineConfig({
  plugins: [svelte()],
  build: {
    // Fixed names, because the Rust binary embeds these exact files.
    rollupOptions: {
      output: { entryFileNames: "app.js", assetFileNames: "app.[ext]", codeSplitting: false },
    },
    // Not embedded. `mise run notices` ships it beside the binary.
    license: { fileName: "licenses.json" },
    modulePreload: false,
    assetsInlineLimit: 0,
  },
  server: {
    // For `npm run dev`: forward API calls as if they came from Portable's own page.
    proxy: { "/api": { target: server, changeOrigin: true, headers: { origin: server } } },
  },
});
