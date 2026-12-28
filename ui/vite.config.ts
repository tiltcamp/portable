import { svelte } from "@sveltejs/vite-plugin-svelte";
import { execFileSync } from "node:child_process";
import { defineConfig, type Plugin } from "vite";

const server = process.env.PORTABLE_DEV_SERVER ?? "http://127.0.0.1:7679";

// For `mise run dev`: signs the page in again whenever the server restarts.
const devSignIn: Plugin = {
  name: "dev-sign-in",
  apply: "serve",
  configureServer({ middlewares }) {
    middlewares.use("/dev-sign-in", (_, response) => {
      try {
        const link = execFileSync(process.env.PORTABLE_DEV_PROGRAM!, ["open", "--print"], { encoding: "utf8" });
        response.end(new URL(link.trim()).hash);
      } catch {
        response.writeHead(503).end();
      }
    });
  },
};

export default defineConfig({
  plugins: [svelte(), devSignIn],
  build: {
    // Fixed names, because the Rust binary embeds these exact files.
    rollupOptions: {
      output: {
        entryFileNames: "app.js",
        assetFileNames: ({ names }) => /(latin(-ext)?)-wght/.exec(names[0] ?? "")?.[1]?.concat(".[ext]") ?? "app.[ext]",
        codeSplitting: false,
      },
    },
    // Not embedded. `mise run notices` ships it beside the binary.
    license: { fileName: "licenses.json" },
    modulePreload: false,
    assetsInlineLimit: 0,
  },
  server: {
    // For `mise run dev`: forward API calls as if they came from Portable's own page.
    proxy: { "/api": { target: server, changeOrigin: true, headers: { origin: server } } },
  },
});
