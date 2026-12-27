import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { defineConfig } from "vitest/config";

// SvelteKit 3 reads its configuration here; svelte.config.js is no longer used.
// A static build (W0.38): openemr-server serves build/, so production runs no
// Node.js process. Every page is a client of the REST and FHIR APIs (W0.39).
export default defineConfig({
  plugins: [sveltekit({ adapter: adapter({ fallback: "200.html" }) })],
  server: {
    // During development, the API and health probes come from openemr-server.
    proxy: {
      "/_health": "http://localhost:1241",
      "/apis": "http://localhost:1241",
      "/audit": "http://localhost:1241",
      "/auth": "http://localhost:1241",
      "/oauth2": "http://localhost:1241",
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts"],
  },
});
