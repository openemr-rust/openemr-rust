// W0.46. Create the database before Playwright launches its web server.
// The server and all fixture helpers receive only the private database URL.
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const parent = process.env.OPENEMR_TEST_DATABASE_URL;
if (!parent) throw new Error("Set OPENEMR_TEST_DATABASE_URL to a test server with CREATEDB");
const url = new URL(parent);
const name = "e2e_" + randomUUID().replaceAll("-", "");
url.pathname = "/" + name;
url.searchParams.delete("dbname");
const sql = (db, statement) =>
  execFileSync("psql", ["-XAtq", "-d", db, "-v", "ON_ERROR_STOP=1", "-c", statement], {
    encoding: "utf8",
  }).trim();

const site = mkdtempSync(join(tmpdir(), "openemr-e2e-site-"));
try {
  sql(parent, `CREATE DATABASE ${name}`);
  try {
    if (sql(url.href, "SELECT current_database()") !== name) throw new Error("Wrong fixture database");
    const child = spawn(process.execPath, [fileURLToPath(import.meta.resolve("@playwright/test/cli")), "test", ...process.argv.slice(2)], {
      env: { ...process.env, OPENEMR_TEST_DATABASE_URL: url.href, OPENEMR_E2E_SITE: site },
      stdio: "inherit",
    });
    for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => child.kill(signal));
    process.exitCode = await new Promise((resolve, reject) => {
      child.once("error", reject);
      child.once("exit", (code) => resolve(code ?? 1));
    });
  } finally {
    sql(parent, `DROP DATABASE ${name} WITH (FORCE)`);
  }
} finally {
  rmSync(site, { recursive: true, force: true });
}
