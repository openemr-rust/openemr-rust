// Browser tests (AC4.66): the static build served by openemr-server, built
// and started here, against the PostgreSQL in OPENEMR_TEST_DATABASE_URL.
import { join, resolve } from "node:path";
import { defineConfig, devices } from "@playwright/test";

const PORT = Number(process.env.OPENEMR_E2E_PORT ?? 18743);
const root = resolve(import.meta.dirname, "..");
const site = process.env.OPENEMR_E2E_SITE;
const database = process.env.OPENEMR_TEST_DATABASE_URL;
if (!site || !database || !/^\/e2e_[0-9a-f]{32}$/.test(new URL(database).pathname)) {
  throw new Error("Use pnpm run test:e2e to create a private site and database (W0.46)");
}

export default defineConfig({
  testDir: "e2e",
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
    command: process.env.OPENEMR_E2E_PREBUILT === "1" ? "target/debug/openemr-server" : "cargo run -q -p openemr-server",
    cwd: root,
    url: `http://localhost:${PORT}/_health/ready`,
    timeout: 600_000,
    reuseExistingServer: false,
    stdout: "pipe",
    env: {
      DB_URL: database,
      DB_AUTO_MIGRATE: "true",
      PORT: String(PORT),
      OPENEMR_WEB_DIR: join(root, "openemr-web", "build"),
      OPENEMR_SITE_DIR: site,
    },
  },
});
