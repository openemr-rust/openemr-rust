// An application's sign-in on the front end's page (AC4.100, AC4.184), in a
// browser against openemr-server and PostgreSQL, with axe-core (W0.40).
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { PASSWORD, USERNAME, makeUser, psql, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

const NAME = "e2e <b>app</b>";
const OFF = `
DELETE FROM globals WHERE gl_name IN ('rest_api', 'site_addr_oath');
DELETE FROM oauth_clients WHERE client_name = '${NAME}';
`;

test.beforeAll(({}, info) => {
  makeUser();
  const origin = info.project.use.baseURL;
  psql(`${OFF}INSERT INTO globals (gl_name, gl_index, gl_value)
    VALUES ('rest_api', 0, '1'), ('site_addr_oath', 0, '${origin}');`);
});
test.afterAll(() => {
  psql(OFF);
  removeUser();
});

async function violations(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  return results.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`);
}

test("with no application waiting, the page says so", async ({ page }) => {
  await page.goto("/oauth/sign-in");
  await expect(page.getByRole("alert")).toContainText("No application is waiting");
  expect(await violations(page)).toEqual([]);
});

/** Register an application, open its request, and sign in. */
async function askAndSignIn(page: Page, request: APIRequestContext, wrongFirst: boolean) {
  const scope = "openid offline_access patient/Observation.rs";
  const registered = await request.post("/oauth2/default/registration", {
    data: { client_name: NAME, redirect_uris: ["https://app.example/cb"], scope },
  });
  const { client_id } = (await registered.json()) as { client_id: string };
  // user/ and patient/ scopes wait for an administrator to enable the client (AC4.89).
  psql(`UPDATE oauth_clients SET is_enabled = 1 WHERE client_id = '${client_id}';`);
  const query = new URLSearchParams({
    response_type: "code",
    client_id,
    scope,
    state: "st",
    code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
    code_challenge_method: "S256",
  });
  await page.goto(`/oauth2/default/authorize?${query}`);
  await expect(page).toHaveURL(/\/oauth\/sign-in$/);
  // The application's name is text, never markup.
  await expect(page.getByText(NAME)).toBeVisible();
  expect(await violations(page), "sign-in").toEqual([]);
  if (wrongFirst) {
    await page.getByLabel("Username").fill(USERNAME);
    await page.getByLabel("Password").fill("not-the-password");
    await page.getByRole("button", { name: "Sign in" }).click();
    await expect(page.getByRole("alert")).toContainText("verify the information");
    expect(await violations(page), "refused").toEqual([]);
  }
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(/\/oauth\/authorize$/);
  await expect(page.getByRole("button", { name: "Authorize" })).toBeVisible();
  await expect(page.getByText(NAME)).toBeVisible();
}

// The application does not exist, so watch for the browser's request to it.
const toApplication = (page: Page) => page.waitForRequest(/^https:\/\/app\.example\/cb\?/, { timeout: 10_000 });

test("an application's request is signed in to, allowed, and answered with a code", async ({ page, request }) => {
  await askAndSignIn(page, request, true);
  expect(await violations(page), "consent").toEqual([]);
  const back = toApplication(page);
  await page.getByRole("button", { name: "Authorize" }).click();
  const answer = new URL((await back).url());
  expect(answer.searchParams.get("code")).toBeTruthy();
  expect(answer.searchParams.get("state")).toBe("st");
});

test("denying sends the application a refusal and no code", async ({ page, request }) => {
  await askAndSignIn(page, request, false);
  const back = toApplication(page);
  await page.getByRole("button", { name: "Deny" }).click();
  const answer = new URL((await back).url());
  expect(answer.searchParams.get("error")).toBe("access_denied");
  expect(answer.searchParams.get("code")).toBeNull();
});

test("with nothing to allow, the consent page says so", async ({ page }) => {
  await page.goto("/oauth/authorize");
  await expect(page.getByRole("alert")).toContainText("No application is waiting");
  expect(await violations(page)).toEqual([]);
});
