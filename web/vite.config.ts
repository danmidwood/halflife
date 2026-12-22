import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";
import { VitePWA } from "vite-plugin-pwa";

// The built app is served by the Rust server, from one origin. In
// development the API and sign-in are proxied to that server instead, so
// the browser sees the same single origin and cookies behave the same way.
export default defineConfig({
  plugins: [
    svelte(),
    VitePWA({
      // One copy of the app, always the newest: there is a single user and
      // nothing on screen that a reload could lose, so an update prompt
      // would be a question with only one answer.
      registerType: "autoUpdate",
      includeAssets: ["icon.svg", "icon-maskable.svg", "apple-touch-icon.png"],
      manifest: {
        name: "Halflife",
        short_name: "Halflife",
        description: "How much is still in you, from a log of doses.",
        start_url: "/",
        scope: "/",
        display: "standalone",
        orientation: "portrait",
        background_color: "#0b0d0c",
        theme_color: "#0b0d0c",
        icons: [
          { src: "/icon-192.png", sizes: "192x192", type: "image/png" },
          { src: "/icon-512.png", sizes: "512x512", type: "image/png" },
          // Android crops icons to its own shape, so this one keeps its
          // drawing inside the middle 80%.
          { src: "/icon-maskable-512.png", sizes: "512x512", type: "image/png", purpose: "maskable" },
        ],
      },
      workbox: {
        globPatterns: ["**/*.{js,css,html,svg,png,ico,woff2}"],
        // A reload on a client-side route gets the app shell from the
        // cache. Everything the server answers for itself is excluded:
        // sign-in is a real navigation, and the API has to be allowed to
        // fail so the app can tell that it is offline.
        navigateFallback: "index.html",
        navigateFallbackDenylist: [/^\/api\//, /^\/auth\//, /^\/healthz$/],
        // Doses, snapshots and the catalog are kept in IndexedDB by the
        // app itself, which knows what is stale and what is queued. A
        // second cache in front of them would only confuse that.
        runtimeCaching: [],
      },
    }),
  ],
  build: { outDir: "dist" },
  server: {
    proxy: {
      "/api": "http://127.0.0.1:8080",
      "/auth": "http://127.0.0.1:8080",
    },
  },
});
