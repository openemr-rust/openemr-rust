// The screens of the day used with the keyboard alone, the focus never lost
// (UI8.3, UI8.5), and each list shown as soon as it comes (UI8.5). The
// patients are synthetic.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { PASSWORD, USERNAME, makeUser, psql, removeUser } from "./database.ts";

test.describe.configure({ mode: "serial" });

const PID = 9601;
const UUID = "9a0e0000-0000-4000-8000-000000009601";

const OFF = `
DELETE FROM globals WHERE gl_name IN ('rest_api', 'rest_fhir_api');
DELETE FROM openemr_postcalendar_events WHERE pc_eid = 9601;
DELETE FROM lists WHERE pid = ${PID};
DELETE FROM prescriptions WHERE id = 9601;
DELETE FROM lbt_data WHERE form_id = 9601;
DELETE FROM transactions WHERE id = 9601;
DELETE FROM form_vitals WHERE pid = ${PID};
DELETE FROM form_soap WHERE pid = ${PID};
DELETE FROM forms WHERE pid = ${PID};
DELETE FROM form_encounter WHERE pid = ${PID};
DELETE FROM patient_data WHERE id BETWEEN 9601 AND 9630;
`;

test.beforeAll(() => {
  makeUser();
  psql(`${OFF}INSERT INTO globals (gl_name, gl_index, gl_value) VALUES ('rest_api', 0, '1'), ('rest_fhir_api', 0, '1');
    INSERT INTO patient_data (id, pid, uuid, pubpid, fname, mname, lname, sex, dob)
    SELECT n, n, ('9a0e0000-0000-4000-8000-00000000' || n)::uuid, 'K' || n, 'Synthetic', '', 'Zzkeys' || n, 'Female', '1990-04-01'
    FROM generate_series(9601, 9626) AS n;
    INSERT INTO lists (id, date, type, title, begdate, activity, pid)
    VALUES (9601, '2025-03-01 08:00:00', 'medication', 'Synthetic aspirin', '2024-05-06 00:00:00', 1, ${PID});
    INSERT INTO prescriptions (id, uuid, patient_id, drug, dosage, quantity, active, date_added, start_date, txDate, usage_category_title, request_intent_title)
    VALUES (9601, '${UUID}', ${PID}, 'Synthetic amoxicillin', '1', '30', 1, '2025-03-04 09:45:00', '2025-03-04', '2025-03-04', '', '');
    INSERT INTO transactions (id, date, title, pid, "user", groupname, authorized)
    VALUES (9601, '2025-02-01 10:00:00', 'LBTlegal', ${PID}, '${USERNAME}', 'Default', 1);
    INSERT INTO lbt_data (form_id, field_id, field_value) VALUES (9601, 'body', 'Synthetic legal note');
    INSERT INTO openemr_postcalendar_events (pc_eid, uuid, pc_catid, pc_pid, pc_title, pc_eventDate, pc_endDate, pc_startTime, pc_endTime, pc_duration, pc_apptstatus, pc_facility, pc_billing_location, pc_aid, pc_multiple)
    VALUES (9601, '${UUID}', 5, '${PID}', 'Synthetic follow-up', '2025-04-05', '2025-04-05', '10:15:00', '10:30:00', 900, '-', 0, 0, '', 0);
    INSERT INTO form_encounter (id, uuid, date, reason, pid, encounter)
    VALUES (9601, '${UUID}', '2025-03-04 09:30:00', 'Synthetic checkup', ${PID}, 96010);
    INSERT INTO form_soap (id, date, pid, activity, subjective, objective, assessment, plan)
    VALUES (9601, '2025-03-04 09:40:00', ${PID}, 1, 'Synthetic complaint', '', '', 'Synthetic plan');
    INSERT INTO form_vitals (id, uuid, date, pid, pulse) VALUES (9601, '${UUID}', '2025-03-04 09:35:00', ${PID}, '62');
    INSERT INTO forms (id, date, encounter, form_name, form_id, pid, formdir, deleted)
    VALUES (9601, '2025-03-04 09:40:00', 96010, 'SOAP', 9601, ${PID}, 'soap', 0),
           (9602, '2025-03-04 09:35:00', 96010, 'Vitals', 9601, ${PID}, 'vitals', 0);`);
});
test.afterAll(() => {
  psql(OFF);
  removeUser();
});

/** Presses Tab (or Shift+Tab) until `target` has the focus. */
async function tabTo(page: Page, target: Locator, key: "Tab" | "Shift+Tab" = "Tab") {
  await expect(target).toBeVisible();
  for (let pressed = 0; pressed < 150; pressed++) {
    if (await target.evaluate((element) => element === document.activeElement)) {
      return;
    }
    await page.keyboard.press(key);
  }
  throw new Error(`${key} never reached ${target}`);
}

async function signIn(page: Page) {
  await page.goto("/login");
  await tabTo(page, page.getByLabel("Username"));
  await page.keyboard.type(USERNAME);
  await page.keyboard.press("Tab");
  await page.keyboard.type(PASSWORD);
  await page.keyboard.press("Enter");
  await expect(page.getByText(`Signed in as ${USERNAME}`)).toBeVisible();
}

test("a patient is found, and their lists changed, by the keyboard alone (UI8.3, UI8.5)", async ({ page }) => {
  await signIn(page);
  await tabTo(page, page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Patient Finder" }));
  await page.keyboard.press("Enter");
  await tabTo(page, page.getByLabel("Last Name"));
  await page.keyboard.type("Zzkeys");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("1–25");
  // The last page has no next one, and its button keeps the focus.
  const next = page.getByRole("button", { name: "Next" });
  await tabTo(page, next);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("26–26");
  await expect(next).toBeDisabled();
  await expect(next).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("status")).toHaveText("1–25");
  await tabTo(page, page.getByRole("link", { name: "Zzkeys9601, Synthetic" }), "Shift+Tab");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Zzkeys9601, Synthetic" })).toBeVisible();

  // A question takes the focus to the answer that changes nothing, and gives it back.
  const remove = page.getByRole("button", { name: "Delete Synthetic aspirin" });
  const keep = page.getByRole("button", { name: "Keep" });
  await tabTo(page, remove);
  await page.keyboard.press("Enter");
  await expect(keep).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(remove).toBeFocused();
  // Edit goes to the form, and Cancel back to the entry.
  const change = page.getByRole("button", { name: "Edit Synthetic aspirin" });
  await page.keyboard.press("Shift+Tab");
  await expect(change).toBeFocused();
  await page.keyboard.press("Enter");
  const form = page.getByRole("form", { name: "Edit Medication" });
  await expect(form.getByLabel("Title")).toBeFocused();
  await tabTo(page, form.getByRole("button", { name: "Cancel" }));
  await page.keyboard.press("Enter");
  await expect(change).toBeFocused();
  // An entry added: the button that saved it keeps the focus.
  const fresh = page.getByRole("form", { name: "New Medication" });
  await tabTo(page, fresh.getByLabel("Title"));
  await page.keyboard.type("Synthetic zinc");
  const add = fresh.getByRole("button", { name: "Add medication" });
  await tabTo(page, add);
  await page.keyboard.press("Space");
  await expect(page.getByText("The medication was saved.")).toBeVisible();
  await expect(add).toBeFocused();
  // An entry deleted takes its button with it: the focus goes to the list's heading.
  await tabTo(page, remove, "Shift+Tab");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Shift+Tab");
  await expect(page.getByRole("button", { name: "Yes, delete" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Synthetic aspirin", { exact: false })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Medications", exact: true })).toBeFocused();
  // A prescription stopped has no button any more.
  await tabTo(page, page.getByRole("button", { name: "Stop Synthetic amoxicillin" }));
  await page.keyboard.press("Enter");
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Prescriptions" })).toBeFocused();
  // A transaction's form opens on its first field, and closing it goes back.
  const legal = page.getByRole("button", { name: "Change Synthetic legal note" });
  const details = page.getByRole("form", { name: "Change Transaction" });
  await tabTo(page, legal);
  await page.keyboard.press("Enter");
  await expect(details.getByLabel("Details")).toBeFocused();
  await tabTo(page, details.getByRole("button", { name: "Save transaction" }));
  await page.keyboard.press("Enter");
  await expect(details).toHaveCount(0);
  await expect(legal).toBeFocused();
});

test("an encounter's forms and the calendar are used by the keyboard alone (UI8.3, UI8.5)", async ({ page }) => {
  await signIn(page);
  await page.goto(`/patient?id=${UUID}`);
  await tabTo(page, page.getByRole("link", { name: "2025-03-04" }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Encounter", exact: true })).toBeVisible();
  const change = page.getByRole("button", { name: "Change encounter" });
  await tabTo(page, change);
  await page.keyboard.press("Enter");
  const details = page.getByRole("form", { name: "Change Encounter" });
  await expect(details.getByLabel("Date of Service")).toBeFocused();
  await tabTo(page, details.getByRole("button", { name: "Cancel" }));
  await page.keyboard.press("Enter");
  await expect(change).toBeFocused();
  const edit = page.getByRole("button", { name: "Edit note" });
  await tabTo(page, edit);
  await page.keyboard.press("Enter");
  const note = page.getByRole("form", { name: "Edit SOAP Note" });
  await expect(note.getByLabel("Subjective")).toBeFocused();
  await tabTo(page, note.getByRole("button", { name: "Cancel" }));
  await page.keyboard.press("Enter");
  await expect(edit).toBeFocused();
  const fresh = page.getByRole("form", { name: "New SOAP Note" });
  await tabTo(page, fresh.getByLabel("Plan"));
  await page.keyboard.type("Written by the keyboard");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(page.getByText("The note was saved.")).toBeVisible();
  await expect(fresh.getByRole("button", { name: "Save" })).toBeFocused();
  // The calendar: from one day to the day with an appointment, and to its patient.
  await page.goto("/calendar?date=2025-04-04");
  await tabTo(page, page.getByRole("link", { name: "Next Day" }));
  await page.keyboard.press("Enter");
  await expect(page.getByText("Synthetic follow-up")).toBeVisible();
  await tabTo(page, page.getByRole("link", { name: /Zzkeys9601/ }));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Zzkeys9601, Synthetic" })).toBeVisible();
});

test("a slow list does not hold back the others (UI8.5)", async ({ page }) => {
  await signIn(page);
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(/\/(surgery|vital)$/, async (route) => {
    await held;
    await route.continue();
  });
  await page.goto(`/patient?id=${UUID}`);
  await expect(page.getByText("Synthetic follow-up")).toBeVisible();
  await expect(page.getByRole("link", { name: "2025-03-04" })).toBeVisible();
  await page.goto(`/encounter?patient=${UUID}&pid=${PID}&eid=96010`);
  await expect(page.getByText("Synthetic complaint")).toBeVisible();
  await expect(page.getByText("62 /min", { exact: true })).toHaveCount(0);
  release();
  await expect(page.getByText("62 /min", { exact: true })).toBeVisible();
});
