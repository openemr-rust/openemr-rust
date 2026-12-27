// The tamper report page (AU5.15), and its accessibility (W0.40): the
// test user is made an administrator for the length of the test, and one
// log row in 2097 is given a checksum that does not match.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { PASSWORD, USERNAME, makeUser, psql, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

const TAMPERED = "e2e_tampered";
const CLEANUP = `
DELETE FROM log_comment_encrypt WHERE log_id IN (SELECT id FROM log WHERE "user" = '${TAMPERED}');
DELETE FROM log WHERE "user" = '${TAMPERED}';
`;

test.beforeAll(() => {
  makeUser();
  psql(
    CLEANUP +
      `WITH l AS (
         INSERT INTO log (date, event, category, "user", groupname, comments, user_notes, patient_id, success, crt_user, log_from, menu_item_id, ccda_doc_id)
         VALUES ('2097-01-02 03:04:05', 'view', 'view', '${TAMPERED}', 'Default', encode('success: e2e row', 'base64'), '', 7, 1, '', 'open-emr', NULL, NULL)
         RETURNING id)
       INSERT INTO log_comment_encrypt (log_id, encrypt, checksum, checksum_api, version)
       SELECT id, 'No', repeat('a', 128), '', 4 FROM l;`,
  );
});
test.afterAll(() => {
  psql(CLEANUP);
  removeUser();
});

async function signIn(page: Page) {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
}

async function violations(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  return results.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`);
}

test("only an administrator sees the report", async ({ page }) => {
  await signIn(page);
  // Not offered in the menu (UI8.45), and refused when asked for.
  await expect(page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "About" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Audit Log Tamper" })).toHaveCount(0);
  await page.goto("/reports/audit-tamper");
  await expect(page.getByRole("alert")).toHaveText("You do not have permission to view this report.");
  expect(await violations(page), "forbidden").toEqual([]);
});

test("a tampered row is reported, with its checksums", async ({ page }) => {
  psql(`INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (11, 9701);`);
  await signIn(page);
  // The menu offers the report to an administrator (UI8.45).
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Audit Log Tamper" }).click();
  await expect(page).toHaveURL(/\/reports\/audit-tamper$/);
  // Today, by default, from midnight.
  await expect(page.getByLabel("Start Date")).toHaveValue(/T00:00(:00)?$/);
  expect(await violations(page), "today").toEqual([]);

  await page.getByLabel("Start Date").fill("2097-01-02T00:00:00");
  await page.getByLabel("End Date").fill("2097-01-02T23:59:59");
  await page.getByLabel("Include Checksum").check();
  await page.getByRole("button", { name: "Refresh" }).click();
  await expect(page.getByRole("status")).toHaveText("Following rows in the audit log have been tampered");
  const row = page.getByRole("row").filter({ hasText: TAMPERED });
  await expect(row).toContainText("Main");
  await expect(row).toContainText("2097-01-02 03:04:05");
  await expect(row).toContainText("success: e2e row");
  await expect(row).toContainText("a".repeat(128));
  // The button under the pointer changes colour over 120 ms as it is enabled
  // again; axe must see it settled, not part-way.
  await expect(page.getByRole("button", { name: "Refresh" })).toBeEnabled();
  await page.mouse.move(0, 0);
  await page.waitForTimeout(300);
  expect(await violations(page), "tampered").toEqual([]);

  // A reversed range is refused.
  await page.getByLabel("Start Date").fill("2097-01-03T00:00:00");
  await page.getByRole("button", { name: "Refresh" }).click();
  await expect(page.getByRole("alert")).toHaveText("Start Date should not be greater than End Date");
});

test("a report that did not check every entry says so", async ({ page }) => {
  await signIn(page);
  await page.route("**/audit/tamper*", (route) =>
    route.fulfill({
      json: { start_date: "2097-01-02 00:00:00", end_date: "2097-01-02 23:59:59", lines: [], complete: false },
    }),
  );
  await page.goto("/reports/audit-tamper");
  await expect(page.getByRole("alert")).toContainText("only the first 5000 were checked");
  await expect(page.getByText("No tampering among the entries checked.")).toBeVisible();
  await expect(page.getByText("No audit log tampering detected")).toHaveCount(0);
  expect(await violations(page), "not complete").toEqual([]);
});

test("a failed refresh clears the previous verdict and allows retry (AU5.15)", async ({ page }) => {
  await signIn(page);
  let status = 200;
  let body = JSON.stringify({ start_date: "2097-01-02 00:00:00", end_date: "2097-01-02 23:59:59", lines: [], complete: true });
  await page.route("**/audit/tamper*", (route) => route.fulfill({ status, body }));
  await page.goto("/reports/audit-tamper");
  const clean = page.getByText(/No audit log tampering detected/);
  await expect(clean).toBeVisible();
  await page.getByLabel("End Date").fill("2097-01-03T23:59:59");
  const refresh = page.getByRole("button", { name: "Refresh" });
  body = "{";
  for (status of [500, 200]) {
    await Promise.all([page.waitForResponse("**/audit/tamper*"), refresh.click()]);
    await expect(page.getByRole("alert")).toContainText("cannot be reached");
    await expect(clean).toHaveCount(0);
    await expect(refresh).toBeEnabled();
  }
});
