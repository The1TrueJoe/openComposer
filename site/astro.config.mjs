import sitemap from "@astrojs/sitemap";
import { defineConfig } from "astro/config";

// GitHub Pages serves the project site under /openComposer/. A custom domain sets
// SITE_URL=https://example.org and SITE_BASE=/ in the workflow.
export default defineConfig({
  site: process.env.SITE_URL ?? "https://the1truejoe.github.io",
  base: process.env.SITE_BASE ?? "/openComposer",
  trailingSlash: "ignore",
  integrations: [sitemap()],
});
