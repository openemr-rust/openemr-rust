// The language chosen at sign-in, in a browser (TR13.10, TR13.11): a
// right-to-left language with two definitions, made and removed here.
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { PASSWORD, USERNAME, makeLanguage, makeUser, removeLanguage, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

test.beforeAll(() => {
  makeUser();
  makeLanguage();
});
test.afterAll(() => {
  removeLanguage();
  removeUser();
});

test("the language chosen at sign-in translates the pages and turns them right to left", async ({ page }) => {
  await page.goto("/login");
  const menu = page.getByLabel("Language");
  await expect(menu).toBeVisible();
  await expect(menu.locator("option").first()).toHaveText("Default - English");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await menu.selectOption({ label: "Testic" });
  await page.getByRole("button", { name: "Sign in" }).click();

  await expect(page.getByText(`Entered as ${USERNAME}`)).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
  // The page starts at the right, does not run off its side, and has no fault axe-core finds (UI8.4).
  const [heading, width] = await page.evaluate(() => {
    const range = document.createRange();
    range.selectNodeContents(document.querySelector("h1")!);
    return [range.getBoundingClientRect(), document.documentElement.clientWidth] as const;
  });
  expect(width - heading.right).toBeLessThan(heading.left);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  const { violations } = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]).analyze();
  expect(violations.map((violation) => violation.id)).toEqual([]);
  // The other pages too.
  await page.getByRole("link", { name: "Alter password" }).click();
  await expect(page.getByRole("heading", { name: "Alter password" })).toBeVisible();
  await page.goto("/mfa");
  await expect(page.getByRole("heading", { name: "Second factors" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("dir", "rtl");
  await page.goto("/");

  // Signing out ends the session's language.
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("link", { name: "Sign in" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("dir", "ltr");
});
