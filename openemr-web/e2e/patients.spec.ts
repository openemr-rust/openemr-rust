// The patient finder (UI8.6), in a browser against openemr-server and
// PostgreSQL, with axe-core (W0.40). The patients are synthetic.
import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { PASSWORD, USERNAME, makeUser, psql, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

const OFF = `
DELETE FROM globals WHERE gl_name IN ('rest_api', 'rest_fhir_api');
DELETE FROM openemr_postcalendar_events WHERE pc_eid IN (9791, 9792);
DELETE FROM lists WHERE pid = 9731;
DELETE FROM insurance_data WHERE pid = 9731;
DELETE FROM prescriptions WHERE id IN (9797, 9798);
DELETE FROM immunizations WHERE id = 9798;
DELETE FROM procedure_result WHERE procedure_result_id = 9804; DELETE FROM procedure_report WHERE procedure_report_id = 9803; DELETE FROM procedure_order_code WHERE procedure_order_id = 9802; DELETE FROM procedure_order WHERE procedure_order_id = 9802;
DELETE FROM employer_data WHERE id = 9799;
DELETE FROM lbt_data WHERE form_id IN (SELECT id FROM transactions WHERE pid = 9731);
DELETE FROM transactions WHERE pid = 9731;
DELETE FROM insurance_companies WHERE id = 9795;
DELETE FROM form_vitals WHERE pid = 9731;
DELETE FROM form_soap WHERE pid = 9731;
DELETE FROM forms WHERE pid = 9731;
DELETE FROM form_encounter WHERE id = 9741 OR pid = 9731;
DELETE FROM patient_data WHERE id BETWEEN 9731 AND 9733;
DELETE FROM patient_data WHERE lname = 'Zznewpatient';
`;

test.beforeAll(() => {
  makeUser();
  psql(`${OFF}INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_api', 0, '1'), ('rest_fhir_api', 0, '1');
    INSERT INTO patient_data (id, pid, uuid, pubpid, fname, mname, lname, sex, dob, phone_home, city)
    VALUES
      (9731, 9731, '9a0e0000-0000-4000-8000-000000009731', 'F9731', 'Synthetic', 'A', 'Zzfinder', 'Female', '1990-04-01', '555-0101', 'Lakeside'),
      (9732, 9732, '9a0e0000-0000-4000-8000-000000009732', 'F9732', 'Another', '', 'Zzfinder', 'Male', '1985-07-09', '555-0102', 'Hillton'),
      (9733, 9733, '9a0e0000-0000-4000-8000-000000009733', 'F9733', 'Third', '', 'Zzother', 'Male', '1970-01-01', '', '');
    INSERT INTO openemr_postcalendar_events (pc_eid, uuid, pc_catid, pc_pid, pc_title, pc_eventDate, pc_endDate, pc_startTime, pc_endTime, pc_duration, pc_apptstatus, pc_facility, pc_billing_location, pc_aid, pc_multiple)
    VALUES (9791, '9a0e0000-0000-4000-8000-000000009791', 5, '9731', 'Synthetic follow-up', '2025-04-05', '2025-04-05', '10:15:00', '10:30:00', 900, '-', 0, 0, '', 0),
           (9792, '9a0e0000-0000-4000-8000-000000009792', 5, '9731', 'Synthetic recall', '2025-06-07', '2025-06-07', '11:00:00', '11:15:00', 900, '-', 0, 0, '', 0);
    INSERT INTO lists (id, uuid, date, type, title, begdate, activity, pid, reaction, diagnosis)
    VALUES (9783, '9a0e0000-0000-4000-8000-000000009783', '2025-03-01 08:00:00', 'allergy', 'Synthetic pollen', '2019-01-01 00:00:00', 1, 9731, 'sneezing', 'SNOMED-CT:256259004');
    INSERT INTO lists (id, date, type, title, begdate, activity, pid)
    VALUES (9781, '2025-03-01 08:00:00', 'medical_problem', 'Synthetic asthma', '2020-02-03 00:00:00', 1, 9731),
           (9782, '2025-03-01 08:00:00', 'medication', 'Synthetic aspirin', '2024-05-06 00:00:00', 1, 9731),
           (9784, '2025-03-01 08:00:00', 'surgery', 'Synthetic appendectomy', '2010-07-08 00:00:00', 1, 9731),
           (9785, '2025-03-01 08:00:00', 'dental', 'Synthetic filling', '2022-09-10 00:00:00', 1, 9731);
    INSERT INTO transactions (id, date, title, pid, "user", groupname, authorized)
    VALUES (9800, '2025-02-01 10:00:00', 'LBTref', 9731, 'e2e_pat', 'Default', 1);
    INSERT INTO lbt_data (form_id, field_id, field_value)
    VALUES (9800, 'body', 'Synthetic referral reason'), (9800, 'refer_date', '2025-02-01'), (9800, 'refer_risk_level', 'low');
    INSERT INTO employer_data (id, uuid, name, city, state, pid, occupation, industry, start_date)
    VALUES (9799, '9a0e0000-0000-4000-8000-000000009799', 'Synthetic Works', 'Lakeside', 'CA', 9731, 'Synthetic welder', 'Synthetic metals', '2019-06-01');
    INSERT INTO immunizations (id, uuid, patient_id, administered_date, cvx_code, lot_number, completion_status, added_erroneously, note, update_date)
    VALUES (9798, '9a0e0000-0000-4000-8000-000000009798', 9731, '2024-10-01 09:00:00', '140', 'SYN-LOT-1', 'Completed', 0, 'Synthetic dose', '2024-10-01 09:00:00');
    INSERT INTO prescriptions (id, uuid, patient_id, drug, dosage, quantity, active, date_added, start_date, txDate, usage_category_title, request_intent_title)
    VALUES (9797, '9a0e0000-0000-4000-8000-000000009797', 9731, 'Synthetic amoxicillin', '1', '30', 1, '2025-03-04 09:45:00', '2025-03-04', '2025-03-04', '', ''),
           (9798, '9a0e0000-0000-4000-8000-000000009798', 9731, 'Synthetic cetirizine', '1', '20', 1, '2025-03-05 09:45:00', '2025-03-05', '2025-03-05', '', '');
    INSERT INTO procedure_order (procedure_order_id, uuid, patient_id, activity, provider_id, encounter_id, date_ordered)
    VALUES (9802, '9a0e0000-0000-4000-8000-000000009802', 9731, 1, 0, 0, '2025-03-04');
    INSERT INTO procedure_order_code (procedure_order_id, procedure_order_seq, procedure_code, procedure_name)
    VALUES (9802, 1, '2345-7', 'Synthetic glucose panel');
    INSERT INTO procedure_report (procedure_report_id, uuid, procedure_order_id, procedure_order_seq, date_report, report_status)
    VALUES (9803, '9a0e0000-0000-4000-8000-000000009803', 9802, 1, '2025-03-05 08:00:00', 'final');
    INSERT INTO procedure_result (procedure_result_id, uuid, procedure_report_id, result_code, result_text, units, result, "range", abnormal, result_status)
    VALUES (9804, '9a0e0000-0000-4000-8000-000000009804', 9803, '2345-7', 'Synthetic glucose', 'mg/dL', '105', '70-99', 'high', 'final');
    INSERT INTO insurance_companies (id, uuid, name) VALUES (9795, '9a0e0000-0000-4000-8000-000000009795', 'Synthetic Mutual');
    INSERT INTO insurance_data (id, uuid, type, provider, plan_name, policy_number, group_number, date, pid)
    VALUES (9796, '9a0e0000-0000-4000-8000-000000009796', 'primary', '9795', 'Synthetic Gold', 'SYN-POL-1', 'SYN-GRP-1', '2024-01-01', 9731);
    INSERT INTO form_encounter (id, uuid, date, reason, pid, encounter)
    VALUES (9741, '9a0e0000-0000-4000-8000-000000009741', '2025-03-04 09:30:00', 'Synthetic checkup', 9731, 97410);
    INSERT INTO form_soap (id, date, pid, activity, subjective, objective, assessment, plan)
    VALUES (9761, '2025-03-04 09:40:00', 9731, 1, 'Synthetic complaint', 'Synthetic finding', 'Synthetic assessment', 'Synthetic plan');
    INSERT INTO forms (id, date, encounter, form_name, form_id, pid, formdir, deleted)
    VALUES (9771, '2025-03-04 09:40:00', 97410, 'SOAP', 9761, 9731, 'soap', 0);
    INSERT INTO form_vitals (id, uuid, date, pid, bps, bpd, pulse)
    VALUES (9751, '9a0e0000-0000-4000-8000-000000009751', '2025-03-04 09:35:00', 9731, '120', '80', '62');
    INSERT INTO forms (id, date, encounter, form_name, form_id, pid, formdir, deleted)
    VALUES (9772, '2025-03-04 09:35:00', 97410, 'Vitals', 9751, 9731, 'vitals', 0);`);
});
test.afterAll(() => {
  psql(OFF);
  removeUser();
});

async function violations(page: Page) {
  // The pointer rests on the button just pressed, and its hover colour fades in;
  // check the page at rest.
  await page.mouse.move(0, 0);
  await page.waitForTimeout(400);
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  return results.violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`);
}

test("a new patient is entered, and opened (UI8.15)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/new-patient");
  await expect(page.getByRole("heading", { name: "New Patient" })).toBeVisible();
  expect(await violations(page), "new patient").toEqual([]);
  // A last name of one letter is refused with the API's message.
  await page.getByLabel("First Name").fill("Synthetic");
  await page.getByLabel("Last Name").fill("Z");
  await page.getByLabel("Sex").selectOption("Female");
  await page.getByLabel("Date of Birth").fill("1991-02-03");
  await page.getByRole("button", { name: "Add Patient" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  expect(await violations(page), "refused patient").toEqual([]);
  await page.getByLabel("Last Name").fill("Zznewpatient");
  await page.getByLabel("City").fill("Newtown");
  await page.getByRole("button", { name: "Add Patient" }).click();
  await expect(page.getByRole("heading", { name: "Zznewpatient, Synthetic" })).toBeVisible();
  await expect(page.getByText("Newtown")).toBeVisible();
  // The patient is changed from the same form (UI8.16).
  await page.getByRole("link", { name: "Edit", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Edit Patient" })).toBeVisible();
  await expect(page.getByLabel("Last Name")).toHaveValue("Zznewpatient");
  expect(await violations(page), "edit patient").toEqual([]);
  await page.getByLabel("City").fill("Oldtown");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Oldtown")).toBeVisible();
  await expect(page.getByText("Newtown")).toHaveCount(0);
  expect(await violations(page), "entered patient").toEqual([]);
});

test("signed out, the finder sends the person to sign in", async ({ page }) => {
  await page.goto("/patients");
  // The first call generates signing keys for the private site. Check the
  // API refusal (AP6.124) before checking the UI redirect (UI8.6).
  const refusal = page.waitForResponse("**/apis/default/api/patient?*");
  await page.getByRole("button", { name: "Search" }).click();
  expect((await refusal).status()).toBe(401);
  await expect(page).toHaveURL(/\/login$/);
});

test("a signed-in user finds patients by name and page through them", async ({ page }) => {
  // Many screens, each checked with axe-core: over half a minute on a busy machine.
  test.slow();
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/patients");
  await expect(page.getByRole("heading", { name: "Patient Finder" })).toBeVisible();
  expect(await violations(page), "empty finder").toEqual([]);
  await page.getByLabel("Last Name").fill("zzfinder");
  await page.getByRole("button", { name: "Search" }).click();
  await expect(page.getByRole("status")).toHaveText("1–2");
  await expect(page.getByRole("cell", { name: "Zzfinder, Another" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Zzfinder, Synthetic A" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Zzother, Third" })).toHaveCount(0);
  // The names searched for stay out of the page's address.
  await expect(page).toHaveURL(/\/patients$/);
  expect(await violations(page), "results").toEqual([]);
  // A row opens the patient's demographics (UI8.7).
  await page.getByRole("link", { name: "Zzfinder, Synthetic A" }).click();
  await expect(page.getByRole("heading", { name: "Zzfinder, Synthetic A" })).toBeVisible();
  // Exact: the employer's "Lakeside, CA" may have loaded by now too.
  await expect(page.getByText("Lakeside", { exact: true })).toBeVisible();
  await expect(page.getByText("555-0101")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Medical Problems" })).toBeVisible();
  await expect(page.getByText("Synthetic asthma (2020-02-03)")).toBeVisible();
  await expect(page.getByText("Synthetic aspirin (2024-05-06)")).toBeVisible();
  await expect(page.getByText("Synthetic appendectomy (2010-07-08)")).toBeVisible();
  await expect(page.getByText("Synthetic filling (2022-09-10)")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Allergies" })).toBeVisible();
  await expect(page.getByText("Synthetic pollen — sneezing (Active)")).toBeVisible();
  const employer = page.getByRole("table", { name: "Employer" });
  await expect(employer.getByRole("cell", { name: "Synthetic Works" })).toBeVisible();
  await expect(employer.getByRole("cell", { name: "Synthetic welder" })).toBeVisible();
  await expect(employer.getByRole("cell", { name: "Lakeside, CA" })).toBeVisible();
  await expect(employer.getByRole("cell", { name: "2019-06-01" })).toBeVisible();
  const immunizations = page.getByRole("table", { name: "Immunizations" });
  await expect(immunizations.getByRole("cell", { name: "SYN-LOT-1" })).toBeVisible();
  // Laboratory results come from FHIR (UI8.32).
  const labs = page.getByRole("table", { name: "Laboratory Results" });
  const glucose = labs.getByRole("row").filter({ hasText: "Synthetic glucose" });
  await expect(glucose.getByRole("cell", { name: "105 mg/dL" })).toBeVisible();
  await expect(glucose.getByRole("cell", { name: "70 – 99" })).toBeVisible();
  await expect(glucose.getByRole("cell", { name: "High" })).toBeVisible();
  await expect(glucose.getByRole("cell", { name: "2025-03-05" })).toBeVisible();
  await expect(immunizations.getByRole("cell", { name: "2024-10-01" })).toBeVisible();
  await expect(immunizations.getByRole("cell", { name: "Completed" })).toBeVisible();
  // The most recent vitals, from FHIR (UI8.38).
  const vitals = page.getByRole("table", { name: "Vitals" });
  await expect(page.getByText("Most recent vitals from: 2025-03-04 09:35")).toBeVisible();
  await expect(vitals.getByRole("cell", { name: "120/80 mm[Hg]" })).toBeVisible();
  await expect(vitals.getByRole("cell", { name: "62 /min" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Prescriptions" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Synthetic amoxicillin", exact: true })).toBeVisible();
  await expect(page.getByRole("table", { name: "Prescriptions" }).getByRole("cell", { name: "2025-03-04" })).toBeVisible();
  // The medication list entries the route also answers are not repeated here.
  await expect(page.getByRole("cell", { name: "Synthetic aspirin" })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Insurance" })).toBeVisible();
  // The tests' user is a physician, who may not read insurers (acct/bill): the name is left out.
  await expect(page.getByRole("cell", { name: "Synthetic Mutual" })).toHaveCount(0);
  await expect(page.getByRole("cell", { name: "Synthetic Gold" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "SYN-POL-1" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Primary" })).toBeVisible();
  const transactions = page.getByRole("table", { name: "Transactions" });
  await expect(transactions.getByRole("cell", { name: "Referral", exact: true })).toBeVisible();
  await expect(transactions.getByRole("cell", { name: "Synthetic referral reason", exact: true })).toBeVisible();
  await expect(transactions.getByRole("cell", { name: "2025-02-01" })).toBeVisible();
  // A referral is added to the transactions; a short reason is refused (UI8.31).
  const referral = page.getByRole("form", { name: "New Referral" });
  await referral.getByLabel("Referral Date").fill("2025-05-07");
  await referral.getByLabel("Reason").fill("x");
  await referral.getByLabel("Referred By (NPI)").fill("1234567893");
  await referral.getByRole("button", { name: "Add referral" }).click();
  await expect(referral.getByRole("alert")).toBeVisible();
  await referral.getByLabel("Reason").fill("Synthetic cardiology review");
  await referral.getByLabel("Risk Level").selectOption("high");
  expect(await violations(page), "new referral").toEqual([]);
  await referral.getByRole("button", { name: "Add referral" }).click();
  await expect(page.getByText("The referral was saved.")).toBeVisible();
  const added = transactions.getByRole("row").filter({ hasText: "Synthetic cardiology review" });
  await expect(added.getByRole("cell", { name: "2025-05-07" })).toBeVisible();
  await expect(added.getByRole("cell", { name: "high" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Appointments" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "2025-04-05 10:15" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Synthetic follow-up", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Encounters" })).toBeVisible();
  await expect(page.getByRole("cell", { name: "Synthetic checkup" })).toBeVisible();
  await expect(page.getByRole("table", { name: "Encounters" }).getByRole("cell", { name: "2025-03-04" })).toBeVisible();
  expect(await violations(page), "demographics").toEqual([]);
  // A problem too short is refused with the API's message; a good one is added (UI8.18).
  const problem = page.getByRole("form", { name: "New Medical Problem" });
  await problem.getByLabel("Title").fill("x");
  await problem.getByLabel("Begin Date").fill("2021-03-04");
  await problem.getByRole("button", { name: "Add medical problem" }).click();
  await expect(problem.getByRole("alert")).toBeVisible();
  expect(await violations(page), "refused problem").toEqual([]);
  await problem.getByLabel("Title").fill("Synthetic eczema");
  await problem.getByRole("button", { name: "Add medical problem" }).click();
  await expect(page.getByText("The medical problem was saved.")).toBeVisible();
  await expect(page.getByText("Synthetic eczema (2021-03-04)")).toBeVisible();
  await expect(problem.getByLabel("Title")).toHaveValue("");
  // The other lists take an entry the same way, the date optional (UI8.18).
  for (const [form, button, title, saved] of [
    ["New Medication", "Add medication", "Synthetic ibuprofen", "The medication was saved."],
    ["New Surgery", "Add surgery", "Synthetic tonsillectomy", "The surgery was saved."],
    ["New Dental Issue", "Add dental issue", "Synthetic crown", "The dental issue was saved."],
  ]) {
    const entry = page.getByRole("form", { name: form });
    await entry.getByLabel("Title").fill(title);
    await entry.getByLabel("Begin Date").fill("2023-01-02");
    await entry.getByRole("button", { name: button }).click();
    await expect(page.getByText(saved)).toBeVisible();
    await expect(page.getByText(`${title} (2023-01-02)`)).toBeVisible();
  }
  const dateless = page.getByRole("form", { name: "New Medication" });
  await dateless.getByLabel("Title").fill("Synthetic vitamin");
  await dateless.getByRole("button", { name: "Add medication" }).click();
  await expect(page.getByText("Synthetic vitamin", { exact: true })).toBeVisible();
  expect(await violations(page), "added entries").toEqual([]);
  // An entry is changed from its list's form (UI8.19): a problem ended, a medication's date cleared.
  await page.getByRole("button", { name: "Edit Synthetic eczema" }).click();
  const ending = page.getByRole("form", { name: "Edit Medical Problem" });
  await expect(ending.getByLabel("Title")).toHaveValue("Synthetic eczema");
  await expect(ending.getByLabel("Begin Date")).toHaveValue("2021-03-04");
  expect(await violations(page), "edit problem").toEqual([]);
  await ending.getByLabel("End Date").fill("2022-05-06");
  await ending.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Synthetic eczema (2021-03-04 – 2022-05-06)")).toBeVisible();
  await expect(page.getByRole("form", { name: "New Medical Problem" })).toBeVisible();
  await page.getByRole("button", { name: "Edit Synthetic ibuprofen" }).click();
  const renaming = page.getByRole("form", { name: "Edit Medication" });
  await renaming.getByLabel("Title").fill("Synthetic naproxen");
  await renaming.getByLabel("Begin Date").fill("");
  await renaming.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Synthetic naproxen", { exact: false }).first()).toBeVisible();
  await expect(page.getByText("Synthetic ibuprofen")).toHaveCount(0);
  await expect(page.getByText("Synthetic naproxen (2023-01-02)")).toHaveCount(0);
  await page.getByRole("button", { name: "Edit Synthetic crown" }).click();
  await page.getByRole("form", { name: "Edit Dental Issue" }).getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("form", { name: "New Dental Issue" }).getByLabel("Title")).toHaveValue("");
  expect(await violations(page), "changed entries").toEqual([]);
  // An entry is deleted only after the person confirms (UI8.20).
  await page.getByRole("button", { name: "Delete Synthetic crown" }).click();
  const asking = page.getByRole("group", { name: "Delete Synthetic crown" });
  await expect(asking).toContainText("Delete this entry?");
  expect(await violations(page), "confirm delete").toEqual([]);
  await asking.getByRole("button", { name: "Keep" }).click();
  await expect(page.getByText("Synthetic crown (2023-01-02)")).toBeVisible();
  await page.getByRole("button", { name: "Delete Synthetic crown" }).click();
  await page.getByRole("button", { name: "Yes, delete" }).click();
  await expect(page.getByText("Synthetic crown (2023-01-02)")).toHaveCount(0);
  await page.getByRole("button", { name: "Delete Synthetic eczema" }).click();
  await page.getByRole("button", { name: "Yes, delete" }).click();
  await expect(page.getByText("Synthetic eczema", { exact: false })).toHaveCount(0);
  await expect(page.getByText("Synthetic asthma (2020-02-03)")).toBeVisible();
  expect(await violations(page), "deleted entries").toEqual([]);
  // An allergy is added by its title, shown by it, and deleted after confirming (UI8.21).
  const allergy = page.getByRole("form", { name: "New Allergy" });
  await allergy.getByLabel("Title").fill("x");
  await allergy.getByRole("button", { name: "Add allergy" }).click();
  await expect(allergy.getByRole("alert")).toBeVisible();
  await allergy.getByLabel("Title").fill("Synthetic latex");
  await allergy.getByRole("button", { name: "Add allergy" }).click();
  await expect(page.getByText("The allergy was saved.")).toBeVisible();
  await expect(page.getByText("Synthetic latex", { exact: false }).first()).toBeVisible();
  expect(await violations(page), "added allergy").toEqual([]);
  await page.getByRole("button", { name: "Delete Synthetic latex" }).click();
  await page.getByRole("button", { name: "Yes, delete" }).click();
  await expect(page.getByText("Synthetic latex", { exact: false })).toHaveCount(0);
  await expect(page.getByText("Synthetic pollen — sneezing (Active)")).toBeVisible();
  // An encounter shows what was recorded at it (UI8.9).
  await page.getByRole("link", { name: "2025-03-04" }).click();
  await expect(page.getByRole("heading", { name: "Encounter", exact: true })).toBeVisible();
  await expect(page.getByText("Synthetic complaint")).toBeVisible();
  await expect(page.getByText("Synthetic plan")).toBeVisible();
  await expect(page.getByText("120 mm[Hg]", { exact: true })).toBeVisible();
  await expect(page.getByText("62 /min", { exact: true })).toBeVisible();
  expect(await violations(page), "encounter").toEqual([]);
  // Vitals: a word where a number belongs is refused; numbers are saved (UI8.11).
  await page.getByLabel("Pulse").last().fill("fast");
  await page.getByRole("button", { name: "Save vitals" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  expect(await violations(page), "refused vitals").toEqual([]);
  await page.getByLabel("Pulse").last().fill("71");
  await page.getByLabel("BP Systolic").last().fill("118");
  await page.getByRole("button", { name: "Save vitals" }).click();
  await expect(page.getByText("The vitals were saved.")).toBeVisible();
  await expect(page.getByText("71", { exact: false }).first()).toBeVisible();
  expect(await violations(page), "saved vitals").toEqual([]);
  // A note too short is refused with the API's message; a good one is saved (UI8.10).
  await page.getByLabel("Subjective").last().fill("x");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  expect(await violations(page), "refused note").toEqual([]);
  await page.getByLabel("Subjective").last().fill("Written in the browser");
  await page.getByLabel("Plan").last().fill("Follow up");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("The note was saved.")).toBeVisible();
  await expect(page.getByText("Written in the browser", { exact: true })).toBeVisible();
  await expect(page.getByLabel("Subjective").last()).toHaveValue("");
  // A note is changed from the same form (UI8.17).
  await page.getByRole("region", { name: /^SOAP Note/ }).filter({ hasText: "Written in the browser" }).getByRole("button", { name: "Edit note" }).click();
  await expect(page.getByRole("heading", { name: "Edit SOAP Note" })).toBeVisible();
  await expect(page.getByLabel("Subjective").last()).toHaveValue("Written in the browser");
  expect(await violations(page), "edit note").toEqual([]);
  await page.getByLabel("Subjective").last().fill("Rewritten in the browser");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Rewritten in the browser", { exact: true })).toBeVisible();
  await expect(page.getByText("Written in the browser", { exact: true })).toHaveCount(0);
  expect(await violations(page), "saved note").toEqual([]);
  await page.goto("/encounter?patient=x&pid=1&eid=2");
  await expect(page.getByRole("alert")).toContainText("No encounter was chosen");
  expect(await violations(page), "no encounter").toEqual([]);
  await page.goBack();
  await page.goBack();
  await page.goto("/patient?id=not-a-uuid");
  await expect(page.getByRole("alert")).toContainText("No patient was chosen");
  expect(await violations(page), "no patient").toEqual([]);
  await page.goto("/patients");
  await page.getByLabel("Last Name").fill("zzfinder");
  await page.getByLabel("Date of Birth").first().fill("1990-04-01");
  await page.getByRole("button", { name: "Search" }).click();
  await expect(page.getByRole("status")).toHaveText("1–1");
  // The other fields narrow the list too (UI8.6): part of a city.
  await page.getByLabel("Date of Birth").first().fill("");
  await page.getByLabel("City").fill("akesid");
  await page.getByRole("button", { name: "Search" }).click();
  await expect(page.getByRole("status")).toHaveText("1–1");
  await expect(page.getByRole("cell", { name: "Zzfinder, Synthetic A" })).toBeVisible();
  await page.getByLabel("City").fill("");
  await page.getByLabel("Last Name").fill("nobody-by-this-name");
  await page.getByLabel("Date of Birth").first().fill("");
  await page.getByRole("button", { name: "Search" }).click();
  await expect(page.getByRole("status")).toHaveText("No patients found");
  expect(await violations(page), "none found").toEqual([]);
});

test("the day's calendar lists its appointments, and an encounter is opened (UI8.27, UI8.28)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  // The day of the synthetic appointment (AP6.130).
  await page.goto("/calendar?date=2025-04-05");
  await expect(page.getByRole("heading", { name: "Appointments 2025-04-05" })).toBeVisible();
  const day = page.getByRole("table", { name: "Appointments" });
  await expect(day.getByRole("cell", { name: "10:15" })).toBeVisible();
  await expect(day.getByRole("cell", { name: "Synthetic follow-up" })).toBeVisible();
  expect(await violations(page), "calendar").toEqual([]);
  // By provider, each provider's appointments apart; one with none named is "No provider" (UI8.44).
  await page.getByRole("link", { name: "By Provider" }).click();
  await expect(page).toHaveURL(/date=2025-04-05&by=provider/);
  const unassigned = page.getByRole("table", { name: "Appointments No provider" });
  await expect(unassigned.getByRole("cell", { name: "Synthetic follow-up" })).toBeVisible();
  expect(await violations(page), "by provider").toEqual([]);
  // Moving a day keeps the providers apart; "One List" joins them again.
  await page.getByRole("link", { name: "Next Day" }).click();
  await expect(page).toHaveURL(/date=2025-04-06&by=provider/);
  await page.getByRole("link", { name: "Previous Day" }).click();
  await page.getByRole("link", { name: "One List" }).click();
  await expect(page).toHaveURL(/date=2025-04-05$/);
  await expect(day.getByRole("cell", { name: "Synthetic follow-up" })).toBeVisible();
  // The day before has none; the date field moves to any day.
  await page.getByRole("link", { name: "Previous Day" }).click();
  await expect(page).toHaveURL(/date=2025-04-04/);
  await expect(page.getByText("No appointments")).toBeVisible();
  await page.getByLabel("Date").fill("2025-04-05");
  await page.getByRole("button", { name: "Show" }).click();
  await expect(page.getByRole("cell", { name: "Synthetic follow-up" })).toBeVisible();
  // The week from its Monday holds the day's appointment, dated (UI8.30).
  await page.getByRole("link", { name: "Week View" }).click();
  await expect(page).toHaveURL(/date=2025-04-05&view=week/);
  await expect(page.getByRole("heading", { name: "Appointments 2025-03-31 – 2025-04-06" })).toBeVisible();
  const week = page.getByRole("table", { name: "Appointments" });
  await expect(week.getByRole("row").filter({ hasText: "Synthetic follow-up" }).getByRole("link", { name: "2025-04-05" })).toBeVisible();
  expect(await violations(page), "week").toEqual([]);
  await page.getByRole("link", { name: "Next Week" }).click();
  await expect(page.getByRole("heading", { name: "Appointments 2025-04-07 – 2025-04-13" })).toBeVisible();
  await expect(page.getByText("No appointments")).toBeVisible();
  await page.getByRole("link", { name: "Previous Week" }).click();
  // The month holds it too, dated, and moves by months (UI8.41).
  // That week's Monday is 2025-03-31, so its month is March.
  await page.getByRole("link", { name: "Month View" }).click();
  await expect(page).toHaveURL(/date=2025-03-31&view=month/);
  await expect(page.getByRole("heading", { name: "Appointments 2025-03" })).toBeVisible();
  await page.getByRole("link", { name: "Next Month" }).click();
  await expect(page.getByRole("heading", { name: "Appointments 2025-04" })).toBeVisible();
  await expect(week.getByRole("row").filter({ hasText: "Synthetic follow-up" }).getByRole("link", { name: "2025-04-05" })).toBeVisible();
  expect(await violations(page), "month").toEqual([]);
  await page.getByRole("link", { name: "Next Month" }).click();
  await expect(page.getByRole("heading", { name: "Appointments 2025-05" })).toBeVisible();
  await page.getByRole("link", { name: "Previous Month" }).click();
  await expect(page.getByRole("heading", { name: "Appointments 2025-04" })).toBeVisible();
  await page.getByRole("link", { name: "2025-04-05" }).click();
  await expect(page.getByRole("heading", { name: "Appointments 2025-04-05" })).toBeVisible();
  // The patient's name opens the patient.
  await page.getByRole("link", { name: "Synthetic Zzfinder" }).click();
  await expect(page.getByRole("heading", { name: "Zzfinder, Synthetic A" })).toBeVisible();
  // A new encounter takes a visit category the user may write (AP6.131) and opens on its page.
  const opening = page.getByRole("form", { name: "New Encounter" });
  await opening.getByLabel("Visit Category").selectOption({ label: "Office Visit" });
  // A physician may not read lists (lists/default), so the class is not asked: it is AMB.
  await expect(opening.getByLabel("Class")).toHaveCount(0);
  await opening.getByLabel("Date of Service").fill("2025-05-06");
  await opening.getByLabel("Reason").fill("Synthetic new visit");
  expect(await violations(page), "new encounter").toEqual([]);
  await opening.getByRole("button", { name: "Open encounter" }).click();
  await expect(page).toHaveURL(/\/encounter\?/);
  await expect(page.getByRole("heading", { name: "Encounter", exact: true })).toBeVisible();
  // Its details, and its reason, date and category changed (UI8.34, UI8.37).
  await expect(page.getByRole("definition").filter({ hasText: "Synthetic new visit" })).toBeVisible();
  await expect(page.getByRole("definition").filter({ hasText: "2025-05-06" })).toBeVisible();
  await page.getByRole("button", { name: "Change encounter" }).click();
  const change = page.getByRole("form", { name: "Change Encounter" });
  await expect(change.getByLabel("Date of Service")).toHaveValue("2025-05-06");
  await expect(change.getByLabel("Visit Category")).toHaveValue(/\d+/);
  await change.getByLabel("Reason").fill("Synthetic changed visit");
  await change.getByLabel("Visit Category").selectOption({ label: "New Patient" });
  await change.getByLabel("Date of Service").fill("2025-05-07");
  expect(await violations(page), "change encounter").toEqual([]);
  await change.getByRole("button", { name: "Save encounter" }).click();
  await expect(page.getByText("The encounter was saved.")).toBeVisible();
  await expect(page.getByRole("definition").filter({ hasText: "Synthetic changed visit" })).toBeVisible();
  await expect(page.getByRole("definition").filter({ hasText: "New Patient" })).toBeVisible();
  await expect(page.getByRole("definition").filter({ hasText: "2025-05-07" })).toBeVisible();
  await page.getByRole("link", { name: "Demographics" }).click();
  const encounters = page.getByRole("table", { name: "Encounters" });
  await expect(encounters.getByRole("cell", { name: "Synthetic changed visit" })).toBeVisible();
  const opened = encounters.getByRole("row").filter({ hasText: "Synthetic changed visit" });
  await expect(opened.getByRole("cell", { name: "New Patient" })).toBeVisible();
  await expect(opened.getByRole("cell", { name: "ambulatory" })).toBeVisible();
  await expect(opened.getByRole("link", { name: "2025-05-07" })).toBeVisible();
});

test("an appointment is deleted from the patient's screen, after a second press (UI8.29)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/patient?id=9a0e0000-0000-4000-8000-000000009731");
  const booked = page.getByRole("table", { name: "Appointments" });
  await expect(booked.getByRole("cell", { name: "Synthetic recall", exact: true })).toBeVisible();
  // The first press asks; keeping it leaves the row.
  await booked.getByRole("button", { name: "Delete Synthetic recall" }).click();
  const asking = page.getByRole("group", { name: "Delete Synthetic recall" });
  await expect(asking.getByText("Delete this appointment?")).toBeVisible();
  expect(await violations(page), "asking").toEqual([]);
  await asking.getByRole("button", { name: "Keep" }).click();
  await expect(booked.getByRole("cell", { name: "Synthetic recall", exact: true })).toBeVisible();
  // Confirmed, the row goes (AP6.76) and the other appointment stays.
  await booked.getByRole("button", { name: "Delete Synthetic recall" }).click();
  await page.getByRole("group", { name: "Delete Synthetic recall" }).getByRole("button", { name: "Yes, delete" }).click();
  await expect(booked.getByRole("cell", { name: "Synthetic recall", exact: true })).toHaveCount(0);
  await expect(booked.getByRole("cell", { name: "Synthetic follow-up", exact: true })).toBeVisible();
  await page.reload();
  await expect(booked.getByRole("cell", { name: "Synthetic follow-up", exact: true })).toBeVisible();
  await expect(booked.getByRole("cell", { name: "Synthetic recall", exact: true })).toHaveCount(0);
});

test("the About page names the version, and says the app is not certified (UI8.33)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.getByRole("link", { name: "About" }).click();
  await expect(page.getByRole("heading", { name: "About" })).toBeVisible();
  await expect(page.getByText("Not certified, and not for real patient data.")).toBeVisible();
  await expect(page.getByRole("definition").first()).toHaveText(/^\d+\.\d+\.\d+/);
  await expect(page.getByText("Registration")).toBeVisible();
  expect(await violations(page), "about").toEqual([]);
});

test("a prescription is stopped from the patient's screen, after a second press (UI8.35)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/patient?id=9a0e0000-0000-4000-8000-000000009731");
  const listed = page.getByRole("table", { name: "Prescriptions" });
  const row = listed.getByRole("row").filter({ hasText: "Synthetic cetirizine" });
  await expect(row.getByRole("cell", { name: "active", exact: true })).toBeVisible();
  // The first press asks; keeping it leaves the prescription active.
  await listed.getByRole("button", { name: "Stop Synthetic cetirizine" }).click();
  const asking = page.getByRole("group", { name: "Stop Synthetic cetirizine" });
  await expect(asking.getByText("Stop this prescription?")).toBeVisible();
  expect(await violations(page), "asking").toEqual([]);
  await asking.getByRole("button", { name: "Keep" }).click();
  await expect(row.getByRole("cell", { name: "active", exact: true })).toBeVisible();
  // Confirmed, it is stopped (AP6.84), stays listed, and offers no second stop.
  await listed.getByRole("button", { name: "Stop Synthetic cetirizine" }).click();
  await page.getByRole("group", { name: "Stop Synthetic cetirizine" }).getByRole("button", { name: "Yes, stop" }).click();
  await expect(row.getByRole("cell", { name: "stopped", exact: true })).toBeVisible();
  await expect(listed.getByRole("button", { name: "Stop Synthetic cetirizine" })).toHaveCount(0);
  await expect(listed.getByRole("button", { name: "Stop Synthetic amoxicillin" })).toBeVisible();
  await page.reload();
  await expect(row.getByRole("cell", { name: "stopped", exact: true })).toBeVisible();
});

test("the vitals over time are tabulated, newest first (UI8.42)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/patient?id=9a0e0000-0000-4000-8000-000000009731");
  await page.getByRole("link", { name: "View all vitals" }).click();
  await expect(page).toHaveURL(/\/vitals\?id=9a0e0000-0000-4000-8000-000000009731/);
  await expect(page.getByRole("heading", { name: "Vitals", level: 1 })).toBeVisible();
  const table = page.getByRole("table", { name: "Vitals" });
  // The fixture's form, and the one an earlier test saved, each a row.
  const fixture = table.getByRole("row").filter({ has: page.getByRole("rowheader", { name: "2025-03-04 09:35" }) });
  await expect(fixture.getByRole("cell", { name: "120/80 mm[Hg]" })).toBeVisible();
  await expect(fixture.getByRole("cell", { name: "62 /min" })).toBeVisible();
  await expect(table.getByRole("columnheader", { name: "Heart rate" })).toBeVisible();
  expect(await violations(page), "vitals").toEqual([]);
  // One measurement's graph, shown and hidden by its button (UI8.43).
  await page.getByRole("button", { name: "Graph Heart rate" }).click();
  await expect(page.getByRole("img", { name: /^Heart rate: \d+ readings/ })).toBeVisible();
  // Each reading a dot titled with its time and value.
  await expect(page.locator("figure circle title").first()).toHaveText(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}: \d/);
  await page.screenshot({ path: "test-results/vitals-graph.png", fullPage: true });
  expect(await violations(page), "vitals graph").toEqual([]);
  await page.getByRole("button", { name: "Graph Heart rate" }).click();
  await expect(page.getByRole("img", { name: /^Heart rate:/ })).toHaveCount(0);
  // A link back to the patient.
  await page.getByRole("link", { name: "Demographics" }).click();
  await expect(page.getByRole("heading", { name: "Zzfinder, Synthetic A" })).toBeVisible();
});

test("a legal note is added to the transactions, and changed (UI8.39, UI8.40)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/patient?id=9a0e0000-0000-4000-8000-000000009731");
  const form = page.getByRole("form", { name: "New Transaction" });
  await form.getByLabel("Type").selectOption({ label: "Legal" });
  await form.getByLabel("Details").fill("Synthetic records request");
  expect(await violations(page), "new transaction").toEqual([]);
  await form.getByRole("button", { name: "Add transaction" }).click();
  await expect(form.getByText("The transaction was saved.")).toBeVisible();
  const row = page.getByRole("table", { name: "Transactions" }).getByRole("row").filter({ hasText: "Synthetic records request" });
  await expect(row.getByRole("cell", { name: "Legal", exact: true })).toBeVisible();
  // Its details are changed in their own form (UI8.40).
  await row.getByRole("button", { name: "Change Synthetic records request" }).click();
  const change = page.getByRole("form", { name: "Change Transaction" });
  await expect(change.getByLabel("Details")).toHaveValue("Synthetic records request");
  await change.getByLabel("Details").fill("Synthetic subpoena");
  expect(await violations(page), "change transaction").toEqual([]);
  await change.getByRole("button", { name: "Save transaction" }).click();
  await expect(change).toHaveCount(0);
  const changed = page.getByRole("table", { name: "Transactions" }).getByRole("row").filter({ hasText: "Synthetic subpoena" });
  await expect(changed.getByRole("cell", { name: "Legal", exact: true })).toBeVisible();
});

test("a referral is changed, and a field it lacks is named as not changed (UI8.36)", async ({ page }) => {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
  await page.goto("/patient?id=9a0e0000-0000-4000-8000-000000009731");
  const transactions = page.getByRole("table", { name: "Transactions" });
  await transactions.getByRole("button", { name: "Change Synthetic referral reason" }).click();
  const form = page.getByRole("form", { name: "Change Referral" });
  await expect(form.getByLabel("Reason")).toHaveValue("Synthetic referral reason");
  await expect(form.getByLabel("Risk Level")).toHaveValue("low");
  expect(await violations(page), "changing").toEqual([]);
  // The referral has a reason and a risk level, so both change (AP6.117).
  await form.getByLabel("Reason").fill("Synthetic changed reason");
  await form.getByLabel("Risk Level").selectOption("high");
  await form.getByRole("button", { name: "Save referral" }).click();
  await expect(form).toHaveCount(0);
  const row = transactions.getByRole("row").filter({ hasText: "Synthetic changed reason" });
  await expect(row.getByRole("cell", { name: "high", exact: true })).toBeVisible();
  // It has no diagnosis field, which AP6.117 does not add: the form says so.
  await transactions.getByRole("button", { name: "Change Synthetic changed reason" }).click();
  await form.getByLabel("Diagnosis").fill("Synthetic angina");
  await form.getByRole("button", { name: "Save referral" }).click();
  await expect(form.getByRole("alert")).toContainText("Diagnosis");
  await form.getByRole("button", { name: "Cancel" }).click();
  await page.reload();
  await expect(transactions.getByRole("cell", { name: "Synthetic changed reason", exact: true })).toBeVisible();
  await expect(transactions.getByRole("cell", { name: "Synthetic angina", exact: true })).toHaveCount(0);
});

async function signIn(page: Page) {
  await page.goto("/login");
  await page.getByLabel("Username").fill(USERNAME);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
}

/** Follow a link to `href` within the app, with no new page load. */
async function follow(page: Page, href: string) {
  await page.evaluate((to) => {
    const link = document.createElement("a");
    link.href = to;
    document.body.append(link);
    link.click();
    link.remove();
  }, href);
}

const FIRST = "9a0e0000-0000-4000-8000-000000009731";
const SECOND = "9a0e0000-0000-4000-8000-000000009732";

test("New Patient, pressed while a patient is edited, enters another and leaves the first (UI8.16)", async ({ page }) => {
  await signIn(page);
  await page.goto(`/new-patient?id=${FIRST}`);
  await expect(page.getByRole("heading", { name: "Edit Patient" })).toBeVisible();
  await expect(page.getByLabel("Last Name")).toHaveValue("Zzfinder");
  await page.getByRole("navigation").getByRole("link", { name: "New Patient" }).click();
  await expect(page.getByRole("heading", { name: "New Patient" })).toBeVisible();
  for (const label of ["First Name", "Last Name", "Sex", "Date of Birth", "City"]) {
    await expect(page.getByLabel(label), label).toHaveValue("");
  }
  await page.getByLabel("First Name").fill("Separate");
  await page.getByLabel("Last Name").fill("Zznewpatient");
  await page.getByLabel("Sex").selectOption("Male");
  await page.getByLabel("Date of Birth").fill("1988-08-08");
  const [sent] = await Promise.all([
    page.waitForRequest((request) => /\/api\/patient/.test(request.url()) && request.method() !== "GET"),
    page.getByRole("button", { name: "Add Patient" }).click(),
  ]);
  expect(sent.method()).toBe("POST");
  await expect(page.getByRole("heading", { name: "Zznewpatient, Separate" })).toBeVisible();
  await page.goto(`/patient?id=${FIRST}`);
  await expect(page.getByRole("heading", { name: "Zzfinder, Synthetic A" })).toBeVisible();
});

test("from one patient to another, a late answer is not shown and saving goes to the one shown (UI8.16)", async ({ page }) => {
  await signIn(page);
  // The first patient's answer is held until the second is shown.
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(`**/api/patient/${FIRST}`, async (route) => {
    await held;
    await route.continue();
  });
  await page.goto(`/new-patient?id=${FIRST}`);
  await expect(page.getByRole("heading", { name: "Edit Patient" })).toBeVisible();
  // While it is read there is no form to save.
  await expect(page.getByRole("status")).toHaveText("Loading…");
  await expect(page.getByRole("form")).toHaveCount(0);
  expect(await violations(page), "loading").toEqual([]);
  await follow(page, `/new-patient?id=${SECOND}`);
  await expect(page.getByLabel("First Name")).toHaveValue("Another");
  const late = page.waitForResponse(`**/api/patient/${FIRST}`);
  release();
  await late;
  await expect(page.getByLabel("First Name")).toHaveValue("Another");
  await page.getByLabel("City").fill("Valleyton");
  const [sent] = await Promise.all([
    page.waitForRequest((request) => request.method() === "PUT"),
    page.getByRole("button", { name: "Save", exact: true }).click(),
  ]);
  expect(sent.url()).toContain(SECOND);
  await expect(page.getByRole("heading", { name: "Zzfinder, Another" })).toBeVisible();
  await expect(page.getByText("Valleyton")).toBeVisible();
  // Between two loaded patients, the form is the second's.
  await page.goto(`/new-patient?id=${SECOND}`);
  await expect(page.getByLabel("City")).toHaveValue("Valleyton");
  await follow(page, `/new-patient?id=${FIRST}`);
  await expect(page.getByLabel("City")).toHaveValue("Lakeside");
});

test("a patient that cannot be loaded has no form, and says why (UI8.16)", async ({ page }) => {
  await signIn(page);
  const none = async (says: string) => {
    await expect(page.getByRole("alert")).toHaveText(says);
    await expect(page.getByRole("heading", { name: "Edit Patient" })).toBeVisible();
    await expect(page.getByRole("form")).toHaveCount(0);
    expect(await violations(page), says).toEqual([]);
  };
  await page.goto("/new-patient?id=9a0e0000-0000-4000-8000-00000000ffff");
  await none("No such patient.");
  await page.goto("/new-patient?id=not-a-uuid");
  await none("No patient was chosen.");
  let status = 403;
  await page.route(`**/api/patient/${FIRST}`, (route) => route.fulfill({ status, json: {} }));
  await page.goto(`/new-patient?id=${FIRST}`);
  await none("You do not have permission to view patients.");
  status = 500;
  await page.goto(`/new-patient?id=${FIRST}`);
  await none("The patient could not be read. Try again shortly.");
  // From there, New Patient is a new patient's form.
  await page.getByRole("navigation").getByRole("link", { name: "New Patient" }).click();
  await expect(page.getByRole("button", { name: "Add Patient" })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a typed note outlives a failed session check and an ended session (UI8.47)", async ({ page }) => {
  await signIn(page);
  await page.goto(`/encounter?patient=${FIRST}&pid=9731&eid=97410`);
  const form = page.getByRole("form", { name: "New SOAP Note" });
  await form.getByLabel("Subjective").fill("Synthetic typed at length");
  let status = 500;
  await page.route("**/auth/session", (route) => route.fulfill({ status, json: {} }));
  await form.getByRole("button", { name: "Save" }).click();
  await expect(form.getByRole("alert")).toHaveText("The service cannot be reached. Try again shortly.");
  await expect(form.getByLabel("Subjective")).toHaveValue("Synthetic typed at length");
  status = 401;
  await form.getByRole("button", { name: "Save" }).click();
  await expect(form.getByRole("alert")).toContainText("You are signed out, so nothing was changed.");
  await expect(form.getByLabel("Subjective")).toHaveValue("Synthetic typed at length");
  expect(await violations(page), "signed out with a note").toEqual([]);
  // A service that fails after the change was sent does not invite a second one.
  await page.unroute("**/auth/session");
  await page.route("**/soap_note", (route) => (route.request().method() === "POST" ? route.fulfill({ status: 500, json: {} }) : route.continue()));
  await form.getByRole("button", { name: "Save" }).click();
  await expect(form.getByRole("alert")).toContainText("may or may not have been saved");
  await page.unroute("**/soap_note");
  await form.getByRole("button", { name: "Save" }).click();
  await expect(form.getByText("The note was saved.")).toBeVisible();
});

test("typed text is not replaced or left without asking (UI8.46)", async ({ page }) => {
  await signIn(page);
  const asked: string[] = [];
  let answer = false;
  page.on("dialog", async (dialog) => {
    asked.push(dialog.type() === "beforeunload" ? "beforeunload" : dialog.message());
    await (answer ? dialog.accept() : dialog.dismiss());
  });
  const question = "You have unsaved changes. Do you want to proceed without saving?";
  await page.goto(`/encounter?patient=${FIRST}&pid=9731&eid=97410`);
  // Editing a stored note with nothing typed asks nothing.
  const stored = page.getByRole("region", { name: /^SOAP Note/ }).first();
  await stored.getByRole("button", { name: "Edit note" }).click();
  await page.getByRole("form", { name: "Edit SOAP Note" }).getByRole("button", { name: "Cancel" }).click();
  expect(asked).toEqual([]);
  // With a new note begun, it asks, and declining keeps the text.
  const form = page.getByRole("form", { name: "New SOAP Note" });
  await form.getByLabel("Plan").fill("Synthetic unsaved plan");
  await stored.getByRole("button", { name: "Edit note" }).click();
  await expect.poll(() => asked).toEqual([question]);
  await expect(form.getByLabel("Plan")).toHaveValue("Synthetic unsaved plan");
  // So does a link, and the browser when the app itself is left.
  await page.getByRole("navigation").getByRole("link", { name: "Calendar" }).click();
  await expect.poll(() => asked).toEqual([question, question]);
  await expect(page).toHaveURL(/\/encounter\?/);
  await expect(form.getByLabel("Plan")).toHaveValue("Synthetic unsaved plan");
  await page.close({ runBeforeUnload: true });
  await expect.poll(() => asked.at(-1)).toBe("beforeunload");
  expect(page.isClosed()).toBe(false);
  // Accepted, the entry replaces the text, and the page is left.
  answer = true;
  await stored.getByRole("button", { name: "Edit note" }).click();
  const editing = page.getByRole("form", { name: "Edit SOAP Note" });
  await expect(editing.getByLabel("Plan")).not.toHaveValue("Synthetic unsaved plan");
  await editing.getByLabel("Plan").fill("Synthetic other plan");
  await page.getByRole("navigation").getByRole("link", { name: "Calendar" }).click();
  await expect(page).toHaveURL(/\/calendar/);
});

test("a transaction saved but not read again is not said to be unchanged (UI8.36, UI8.40)", async ({ page }) => {
  await signIn(page);
  await page.goto(`/patient?id=${FIRST}`);
  const list = page.getByRole("table", { name: "Transactions" });
  const breakList = () => page.route("**/api/patient/9731/transaction", (route) => route.fulfill({ status: 500, json: {} }));
  await list.getByRole("button", { name: "Change Synthetic subpoena" }).click();
  const legal = page.getByRole("form", { name: "Change Transaction" });
  await legal.getByLabel("Details").fill("Synthetic summons");
  await breakList();
  await legal.getByRole("button", { name: "Save transaction" }).click();
  const unchecked = "The change was saved, but could not be read back to check it.";
  await expect(legal.getByRole("status")).toHaveText(unchecked);
  await expect(legal.getByRole("alert")).toHaveCount(0);
  await page.unroute("**/api/patient/9731/transaction");
  await page.reload();
  await expect(list.getByRole("cell", { name: "Synthetic summons", exact: true })).toBeVisible();
  await list.getByRole("button", { name: "Change Synthetic changed reason" }).click();
  const referral = page.getByRole("form", { name: "Change Referral" });
  await referral.getByLabel("Reason").fill("Synthetic last reason");
  await breakList();
  await referral.getByRole("button", { name: "Save referral" }).click();
  await expect(referral.getByRole("status")).toHaveText(unchecked);
  await expect(referral.getByRole("alert")).toHaveCount(0);
});

test("namesakes get separate tables in By Provider (UI8.44)", async ({ page }) => {
  await signIn(page);
  await page.route("**/api/appointment?date=*", (route) =>
    route.fulfill({ json: ["7", "8", null].map((pc_aid, index) => ({
      pc_aid, pc_eid: String(index + 1), pc_eventDate: "2025-04-05", pc_startTime: "10:00:00",
      pce_aid_fname: pc_aid ? "Synthetic" : null, pce_aid_lname: pc_aid ? "Same" : null,
      pc_title: "Synthetic appointment " + index, pc_apptstatus: "", puuid: null,
    })) }),
  );
  await page.goto("/calendar?date=2025-04-05&by=provider");
  await expect(page.getByRole("table", { name: "Appointments Synthetic Same" })).toHaveCount(2);
  await expect(page.getByRole("table", { name: "Appointments No provider" })).toHaveCount(1);
});

// UI8.47. Each response follows a submitted change, so a second click
// could duplicate the record. Only a real confirmed save clears the form.
async function checkUnconfirmed(page: Page, form: Locator, field: string, button: string, path: string, saved: string) {
  const input = form.getByLabel(field, { exact: true });
  const draft = await input.inputValue();
  expect(draft).not.toBe("");
  const submit = form.getByRole("button", { name: button, exact: true });
  for (const [status, contentType, body] of [
    [201, "application/json", "{"],
    [201, "application/json", "{}"],
    [200, "text/html", "<html>"],
  ] as const) {
    await page.route(path, (route) => route.fulfill({ status, contentType, body }), { times: 1 });
    await Promise.all([page.waitForResponse((r) => r.request().method() === "POST" && r.url().endsWith(path.slice(2))), submit.click()]);
    await expect(submit).toBeEnabled();
    await expect(form.getByRole("alert")).toContainText("may or may not have been saved");
    await expect(input).toHaveValue(draft);
    await expect(form.getByText(saved)).toHaveCount(0);
  }
  await submit.click();
  await expect(form.getByText(saved)).toBeVisible();
}

test("encounter drafts survive malformed success responses (UI8.47)", async ({ page }) => {
  await signIn(page);
  await page.goto(`/encounter?patient=${FIRST}&pid=9731&eid=97410`);
  const note = page.getByRole("form", { name: "New SOAP Note" });
  await note.getByLabel("Subjective").fill("Synthetic note to keep");
  await checkUnconfirmed(page, note, "Subjective", "Save", "**/soap_note", "The note was saved.");
  const vitals = page.getByRole("form", { name: "New Vitals" });
  await vitals.getByLabel("Pulse").fill("73");
  await checkUnconfirmed(page, vitals, "Pulse", "Save vitals", "**/vital", "The vitals were saved.");
});

test("transaction drafts survive malformed success responses (UI8.47)", async ({ page }) => {
  await signIn(page);
  await page.goto(`/patient?id=${FIRST}`);
  const legal = page.getByRole("form", { name: "New Transaction" });
  await legal.getByLabel("Type").selectOption({ label: "Legal" });
  await legal.getByLabel("Details").fill("Synthetic details to keep");
  await checkUnconfirmed(page, legal, "Details", "Add transaction", "**/transaction", "The transaction was saved.");
  const referral = page.getByRole("form", { name: "New Referral" });
  await referral.getByLabel("Referral Date").fill("2025-05-07");
  await referral.getByLabel("Referred By (NPI)").fill("1234567893");
  await referral.getByLabel("Reason").fill("Synthetic reason to keep");
  await checkUnconfirmed(page, referral, "Reason", "Add referral", "**/transaction", "The referral was saved.");
});
