// Browser tests (AC4.66): the static build served by openemr-server, built
// and started here, against the PostgreSQL in OPENEMR_TEST_DATABASE_URL.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { defineConfig, devices } from "@playwright/test";

const PORT = Number(process.env.OPENEMR_E2E_PORT ?? 18743);
const root = resolve(import.meta.dirname, "..");
// A site of its own, so the site keys it makes go away with it.
const site = mkdtempSync(join(tmpdir(), "openemr-e2e-site-"));

export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/keys.ts",
  globalTeardown: "./e2e/keys.ts",
  fullyParallel: false,
  workers: 1,
  forbidOnly: !!process.env.CI,
  retries: 0,
  // A shared CI runner has been seen to take over five seconds to sign in
  // (2026-12-13); a real failure still fails, only later.
  expect: { timeout: process.env.CI ? 15_000 : 5_000 },
  reporter: process.env.CI ? "github" : "list",
  use: {
    baseURL: `http://localhost:${PORT}`,
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    command: "cargo run -q -p openemr-server",
    cwd: root,
    url: `http://localhost:${PORT}/_health/ready`,
    timeout: 600_000,
    reuseExistingServer: false,
    stdout: "pipe",
    env: {
      DB_URL: process.env.OPENEMR_TEST_DATABASE_URL ?? "",
      DB_AUTO_MIGRATE: "true",
      PORT: String(PORT),
      OPENEMR_WEB_DIR: join(root, "openemr-web", "build"),
      OPENEMR_SITE_DIR: site,
    },
  },
});
