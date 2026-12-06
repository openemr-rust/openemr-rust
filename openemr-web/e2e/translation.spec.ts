// The language chosen at sign-in, in a browser (TR13.10, TR13.11): a
// right-to-left language with two definitions, made and removed here.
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
