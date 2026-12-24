// Signing in, changing one's password, and TOTP, in a browser against
// openemr-server and PostgreSQL (AC4.66).
import { expect, test, type Page } from "@playwright/test";
import { NEW_PASSWORD, PASSWORD, USERNAME, makeUser, removeUser } from "./database.ts";
import { totp } from "./totp.ts";

test.describe.configure({ mode: "serial" });

test.beforeAll(() => makeUser());
test.afterAll(() => removeUser());

async function signIn(page: Page, password: string) {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
}

async function signOut(page: Page) {
  await page.goto("/");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("link", { name: "Sign in" })).toBeVisible();
}

test("a wrong password is refused without saying why, the right one signs in", async ({ page }) => {
  await signIn(page, "not-the-password");
  await expect(page.getByRole("alert")).toHaveText(/./);
  await expect(page).toHaveURL(/\/login$/);
  await signIn(page, PASSWORD);
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await signOut(page);
});

test("a signed-out visitor is sent to sign in", async ({ page }) => {
  await page.goto("/password");
  await expect(page).toHaveURL(/\/login$/);
  await page.goto("/mfa");
  await expect(page).toHaveURL(/\/login$/);
});

test("the password is changed, and only the new one then signs in", async ({ page }) => {
  await signIn(page, PASSWORD);
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.getByRole("link", { name: "Change password" }).click();
  await page.getByLabel("Current password").fill(PASSWORD);
  await page.getByLabel("New password", { exact: true }).fill(NEW_PASSWORD);
  await page.getByLabel("New password again").fill("something else");
  await page.getByRole("button", { name: "Change password" }).click();
  await expect(page.getByRole("alert")).toHaveText("The new passwords do not match.");

  await page.getByLabel("Current password").fill("wrong-current-1!");
  await page.getByLabel("New password", { exact: true }).fill(NEW_PASSWORD);
  await page.getByLabel("New password again").fill(NEW_PASSWORD);
  await page.getByRole("button", { name: "Change password" }).click();
  await expect(page.getByRole("alert")).toHaveText(/./);

  await page.getByLabel("Current password").fill(PASSWORD);
  await page.getByLabel("New password", { exact: true }).fill(NEW_PASSWORD);
  await page.getByLabel("New password again").fill(NEW_PASSWORD);
  await page.getByRole("button", { name: "Change password" }).click();
  await expect(page.getByText("Your password has been changed.")).toBeVisible();
  // The form has gone, so the focus is on the page's heading (UI8.3).
  await expect(page.getByRole("heading", { name: "Change password", level: 1 })).toBeFocused();
  // This session stays signed in after its own change (AC4.63).
  await page.getByRole("link", { name: "Continue" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await signOut(page);

  await signIn(page, PASSWORD);
  await expect(page.getByRole("alert")).toHaveText(/./);
  await signIn(page, NEW_PASSWORD);
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await signOut(page);
});

test("an authenticator app is registered, asked for at sign-in, and deleted", async ({ page }) => {
  await signIn(page, NEW_PASSWORD);
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.getByRole("link", { name: "Multi-factor authentication" }).click();
  await expect(page.getByText("None registered.")).toBeVisible();
  await page.getByLabel("Password").fill(NEW_PASSWORD);
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("img", { name: "QR code holding your new key" })).toBeVisible();
  const secret = (await page.locator("code").textContent()) ?? "";
  expect(secret).toMatch(/^[A-Z2-7]{32}$/);
  const registered = totp(secret);
  // Each step's field has the focus (UI8.3).
  await expect(page.getByRole("textbox", { name: "Code", exact: true })).toBeFocused();
  await page.getByRole("textbox", { name: "Code", exact: true }).fill(registered);
  await page.getByRole("button", { name: "Register" }).click();
  await expect(page.getByText("Your authenticator app is registered.")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Multi-factor authentication" })).toBeFocused();
  await expect(page.getByRole("cell", { name: "App Based 2FA" })).toBeVisible();
  await signOut(page);

  await signIn(page, NEW_PASSWORD);
  await expect(page.getByText("Enter the six-digit code from your authenticator app.")).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Code", exact: true })).toBeFocused();
  // The code used to register cannot be used again (AC4.58).
  await page.getByRole("textbox", { name: "Code", exact: true }).fill(registered);
  await page.getByRole("button", { name: "Verify" }).click();
  await expect(page.getByRole("alert")).toHaveText("The code you entered was not valid");
  await page.getByRole("textbox", { name: "Code", exact: true }).fill(totp(secret, 1));
  await page.getByRole("button", { name: "Verify" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();

  await page.getByRole("link", { name: "Multi-factor authentication" }).click();
  await page.getByRole("button", { name: "Delete" }).click();
  await expect(page.getByLabel("Password")).toBeFocused();
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("button", { name: "Delete" })).toBeFocused();
  await page.getByRole("button", { name: "Delete" }).click();
  await page.getByLabel("Password").fill(NEW_PASSWORD);
  await page.getByRole("button", { name: "Delete" }).last().click();
  await expect(page.getByText("Delete successful.")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Multi-factor authentication" })).toBeFocused();
  await expect(page.getByText("None registered.")).toBeVisible();
  await signOut(page);

  await signIn(page, NEW_PASSWORD);
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
});
