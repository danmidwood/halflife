import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

// The built app is served by the Rust server, from one origin. In
// development the API and sign-in are proxied to that server instead, so
// the browser sees the same single origin and cookies behave the same way.
export default defineConfig({
  plugins: [svelte()],
  build: { outDir: "dist" },
  server: {
    proxy: {
      "/api": "http://127.0.0.1:8080",
      "/auth": "http://127.0.0.1:8080",
    },
  },
});
