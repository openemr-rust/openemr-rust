// An application's sign-in on the front end's page (AC4.100, AC4.184), in a
// browser against openemr-server and PostgreSQL, with axe-core (W0.40).
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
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

test("an application's request leads to sign-in and on to consent", async ({ page, request }) => {
  const registered = await request.post("/oauth2/default/registration", {
    data: { client_name: NAME, redirect_uris: ["https://app.example/cb"], scope: "openid" },
  });
  const { client_id } = (await registered.json()) as { client_id: string };
  const query = new URLSearchParams({
    response_type: "code",
    client_id,
    scope: "openid",
    code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
    code_challenge_method: "S256",
  });
  await page.goto(`/oauth2/default/authorize?${query}`);
  await expect(page).toHaveURL(/\/oauth\/sign-in$/);
  // The application's name is text, never markup.
  await expect(page.getByText(NAME)).toBeVisible();
  expect(await violations(page), "sign-in").toEqual([]);

  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill("not-the-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toContainText("verify the information");
  expect(await violations(page), "refused").toEqual([]);

  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(/\/oauth2\/default\/scope-authorize-confirm$/);
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();

  // Allowing sends the browser back to the application with a code.
  // The application does not exist, so watch for the browser's request to it.
  const back = page.waitForRequest(/^https:\/\/app\.example\/cb\?(.*&)?code=/, { timeout: 10_000 });
  await page.locator('button[name="proceed"]').click();
  expect((await back).method()).toBe("GET");
});
