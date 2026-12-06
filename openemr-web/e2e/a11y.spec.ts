// Accessibility of every page (W0.40): axe-core finds no WCAG 2.2 A or AA
// violation, signed out and signed in.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { PASSWORD, USERNAME, makeUser, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

test.beforeAll(() => makeUser());
test.afterAll(() => removeUser());

async function violations(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  return results.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`);
}

test("signed-out pages", async ({ page }) => {
  for (const path of ["/", "/login"]) {
    await page.goto(path);
    await expect(page.locator("h1")).toBeVisible();
    expect(await violations(page), path).toEqual([]);
  }
  // A refused sign-in shows an alert.
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill("not-the-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  expect(await violations(page), "/login refused").toEqual([]);
});

test("signed-in pages", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  expect(await violations(page), "/").toEqual([]);
  for (const path of ["/password", "/mfa"]) {
    await page.goto(path);
    await expect(page.locator("h1")).toBeVisible();
    await expect(page.getByRole("button").first()).toBeEnabled();
    expect(await violations(page), path).toEqual([]);
  }
  // The authenticator step, with its QR code.
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("img", { name: "QR code holding your new key" })).toBeVisible();
  expect(await violations(page), "/mfa enrolment").toEqual([]);
});
