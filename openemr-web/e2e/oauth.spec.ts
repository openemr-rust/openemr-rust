// An application's sign-in on the front end's page (AC4.100, AC4.184), in a
// browser against openemr-server and PostgreSQL, with axe-core (W0.40).
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type APIRequestContext, type Page } from "@playwright/test";
import { PASSWORD, USERNAME, makeUser, psql, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

const NAME = "e2e <b>app</b>";
const OFF = `
DELETE FROM globals WHERE gl_name IN ('rest_api', 'rest_fhir_api', 'site_addr_oath');
DELETE FROM patient_data WHERE id = 9702;
DELETE FROM oauth_clients WHERE client_name = '${NAME}';
`;

test.beforeAll(({}, info) => {
  makeUser();
  const origin = info.project.use.baseURL;
  psql(`${OFF}INSERT INTO globals (gl_name, gl_index, gl_value)
    VALUES ('rest_api', 0, '1'), ('rest_fhir_api', 0, '1'), ('site_addr_oath', 0, '${origin}');
    INSERT INTO patient_data (id, pid, uuid, fname, mname, lname, sex, dob)
    VALUES (9702, 9702, '9a0e0000-0000-4000-8000-000000009702', 'Synthetic', '', 'Zzyzxe2e', 'Female', '1990-04-01');`);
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
async function askAndSignIn(
  page: Page,
  request: APIRequestContext,
  wrongFirst: boolean,
  scope = "openid offline_access patient/Observation.rs",
) {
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
}

async function onConsent(page: Page) {
  await expect(page).toHaveURL(/\/oauth\/authorize$/);
  await expect(page.getByRole("button", { name: "Authorize" })).toBeVisible();
  await expect(page.getByText(NAME)).toBeVisible();
}

// The application does not exist, so watch for the browser's request to it.
const toApplication = (page: Page) => page.waitForRequest(/^https:\/\/app\.example\/cb\?/, { timeout: 10_000 });

test("an application's request is signed in to, allowed, and answered with a code", async ({ page, request }) => {
  await askAndSignIn(page, request, true);
  await onConsent(page);
  expect(await violations(page), "consent").toEqual([]);
  const back = toApplication(page);
  await page.getByRole("button", { name: "Authorize" }).click();
  const answer = new URL((await back).url());
  expect(answer.searchParams.get("code")).toBeTruthy();
  expect(answer.searchParams.get("state")).toBe("st");
});

test("denying sends the application a refusal and no code", async ({ page, request }) => {
  await askAndSignIn(page, request, false);
  await onConsent(page);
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

test("an application that needs a patient has one chosen before consent", async ({ page, request }) => {
  await askAndSignIn(page, request, false, "openid launch/patient patient/Observation.rs");
  await expect(page).toHaveURL(/\/oauth\/patient$/);
  await page.getByLabel("Last Name").fill("nobody-by-this-name");
  await page.getByRole("button", { name: "Search" }).click();
  await expect(page.getByRole("status")).toContainText("No patients to select");
  await page.getByLabel("Last Name").fill("zzyzxe");
  await page.getByRole("button", { name: "Search" }).click();
  await expect(page.getByText("Synthetic Zzyzxe2e", { exact: true })).toBeVisible();
  // The names searched for stay out of the page's address.
  await expect(page).toHaveURL(/\/oauth\/patient$/);
  expect(await violations(page), "patient selection").toEqual([]);
  await page.getByRole("button", { name: "Select patient: Synthetic Zzyzxe2e" }).click();
  await onConsent(page);
  // What is asked for is said in words, not as the scope's name (AC4.161).
  await expect(page.getByRole("checkbox", { name: /ask for a patient to be selected/ })).toBeChecked();
  await expect(page.getByText("launch/patient")).toHaveCount(0);
  const back = toApplication(page);
  await page.getByRole("button", { name: "Authorize" }).click();
  expect(new URL((await back).url()).searchParams.get("code")).toBeTruthy();
});

test("with no signed-in request, the patient page says so", async ({ page }) => {
  await page.goto("/oauth/patient");
  await expect(page.getByRole("alert")).toContainText("No application is waiting");
  expect(await violations(page)).toEqual([]);
});

// The service's app id is always https (AC4.67), so no key can pass over the
// test's http; this shows the page asks the key and posts what it says.
test("a user with a security key is asked for it, and its answer is checked", async ({ page, request }) => {
  psql(`INSERT INTO login_mfa_registrations (user_id, name, method, var1)
    VALUES (9701, 'e2e key', 'U2F', '{"keyHandle":"ZTJlIGtleQ","publicKey":"AAAA","certificate":"","counter":0}');`);
  await page.addInitScript(() => {
    const bytes = () => new TextEncoder().encode("synthetic").buffer;
    navigator.credentials.get = async () =>
      ({
        rawId: new TextEncoder().encode("e2e key").buffer,
        response: { clientDataJSON: bytes(), authenticatorData: bytes(), signature: bytes() },
      }) as unknown as Credential;
  });
  await askAndSignIn(page, request, false);
  await expect(page.getByRole("button", { name: "Use security key" })).toBeVisible();
  await expect(page.getByLabel("Code")).toHaveCount(0);
  expect(await violations(page), "security key").toEqual([]);
  await page.getByRole("button", { name: "Use security key" }).click();
  await expect(page.getByRole("alert")).toContainText("Invalid code");
  psql("DELETE FROM login_mfa_registrations WHERE user_id = 9701;");
});
