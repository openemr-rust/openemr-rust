# User interface

Normative. Prefix `UI8` (registered in [`../index.md`](../index.md)).
The screens of the clinical user interface, taken from OpenEMR's `interface/`
tree, so that no screen is forgotten and each one names the API it needs.
This first part is the **inventory**; the behaviour of each screen is written
screen by screen as it is built, under the same prefix.

The source is OpenEMR 8.6.0 at `72d558ee` (`W0.9`): the directories of
`interface/` and `interface/README.md`. The rules the screens obey are
`W0.38`–`W0.40` and `W0.41`–`W0.45`: SvelteKit 3, Svelte 5, Lily Design
System, only the specified API, WCAG 2.2 AA.

## Rules

- **UI8.1** Every screen of OpenEMR that a person reaches from the menus
  (`interface/main/tabs/menu/menus/*.json` and its `patient_menus/standard.json`)
  MUST be in the inventory below, as built, as waiting for its API, as
  replaced by another screen, or as dropped with a reason.
  A screen that is only a popup, an AJAX endpoint, or an include is listed
  with the screen that uses it, not on its own. The inventory's paths start
  at `interface/`, or at the source's root where a menu's address does.
  Evidence: `openemr-schema` `tests/menus.rs` (each address of the five
  menu files).
- **UI8.2** A screen reads and writes only through the endpoints the API
  specification names (`W0.39`). A screen whose endpoint is not yet specified
  is marked **no API yet**, and the endpoint is specified first (`W0.41`).
  Evidence: `src/lib/specified.test.ts` (each address in the app's source is
  a route of `AP6.9` or `FH7.1`, is named in the specification, or is one of
  the app's own pages; only `src/lib/` calls `fetch`).
- **UI8.3** Each screen meets WCAG 2.2 AA at the least (`W0.40`): every
  control reachable and operable by keyboard alone, every field with a label,
  every status shown by more than colour, and focus never lost when a
  dialog opens or closes. The same holds for a control that goes away or is
  disabled when it is used. A question takes the focus to the answer that
  changes nothing, and gives it back to its button, or to its list's heading
  when the button went with its entry; a form that opens takes it to its
  first field, and Cancel gives it back to the button that opened the form;
  a button that is disabled while it works, or on the last page of a list,
  keeps it. Evidence: `e2e/keyboard.spec.ts` and `e2e/auth.spec.ts` (the
  keyboard and the focus), `e2e/a11y.spec.ts` and the axe-core checks in the
  other browser tests (labels, names and contrast; axe-core cannot see every
  use of colour alone).
- **UI8.4** OpenEMR's themes (`light`, `manila`, the `color_*` variants and
  their `rtl_` forms) are replaced by Lily's tokens. Right-to-left languages
  MUST still lay out correctly (`TR13`). Evidence: `e2e/translation.spec.ts`
  (a right-to-left page starts at the right and does not overflow, with
  axe-core), `src/lib/specified.test.ts` (no colour is written in the app's own
  source). **Not yet:** a translated page still
  declares `lang="en"`, against `W0.40` (WCAG 3.1.1): `TR13.6` answers no
  language code, and OpenEMR's own codes (`lang_languages.lang_code`) are not
  all those `lang` takes ("se" is its Swedish, "el" its Latin American
  Spanish).
- **UI8.5** The calendar, the patient finder, and the encounter forms are the
  screens a clinician uses all day; each MUST be usable with the keyboard
  without the pointer, and each MUST show its first rows before the rest of
  the page has loaded: a list is shown as soon as its own answer comes,
  whatever the others do. A week or a month of the calendar is one list
  (`UI8.30`, `UI8.41`), shown when its days have all been read. Evidence:
  `e2e/keyboard.spec.ts` (the finder, a chart, an encounter's forms and the
  day view without a pointer; a slow list held back while the others show).

- **UI8.6** The **patient finder**, `/patients`, calls the standard API with
  the signed-in session (`AP6.124`) and no other source. It searches
  `GET /api/patient` (`AP6.44`) by first name, last name, date of birth, home
  phone, mobile phone, email, city, and postal code, each narrowing the list
  (the names, city and postal code by any part, the others exactly, as the
  API searches them), ordered by surname then first name,
  with a page of 25 (it asks for 26 to know whether a next page exists). The
  names searched for stay out of the page's address. It lists name, ID
  (`pubpid`), date of birth, sex, home phone, and city, and says "No patients
  found" for an empty answer. A `401` sends the person to sign in; a `403`
  says they may not view patients. Evidence: `openemr-web`
  `src/lib/patients.test.ts` and `e2e/patients.spec.ts` (axe-core, WCAG 2.2
  AA, in each state). **Not yet:** searching by `pubpid` (the API does not search it),
  by `ss` and street, and the Lily `svelte-data-grid`.

- **UI8.7** The **demographics** screen, `/patient?id=<uuid>`, reads one
  patient with `GET /api/patient/:puuid` (`AP6.46`) and shows, as a
  description list, the ID (`pubpid`), title, date of birth, sex, the phones,
  email, address (street, "City, State Postal", country) and language that
  the patient has; an empty field is left out. The heading is the name as
  the finder shows it. Each row of the finder (`UI8.6`) links to it. An `id`
  that is not a uuid says "No patient was chosen" without calling the API;
  a patient the API does not find says "No such patient" (`400`), and one that
  could not be read says so; `401` goes to sign
  in and `403` says the person may not view patients. The uuid is in the
  address because the page is a static build, so the address holds no
  names. Evidence: `src/lib/patient.test.ts`, `e2e/patients.spec.ts` (axe).
  **Not yet:** editing (`PUT /api/patient/:puuid`), insurance, employer,
  contacts, and the layout-driven fields (`layout_options`).

- **UI8.8** The demographics screen (`UI8.7`) lists the patient's
  **encounters** below the demographics, from
  `GET /api/patient/:puuid/encounter` (`AP6.51`), newest first as the API
  answers: date, reason, class, category, facility, and provider. A patient
  with none (`404` there) shows "No encounters"; a `403` says the person may
  not view encounters, without hiding the demographics; any other failure says
  the encounters could not be read. **Not yet:** opening an encounter, and
  creating one. Evidence: `src/lib/encounters.test.ts`, `e2e/patients.spec.ts`.

- **UI8.9** The date of an encounter in the list (`UI8.8`) opens the
  **encounter** screen, `/encounter?patient=<uuid>&pid=<pid>&eid=<number>`,
  which shows what was recorded at it, read through the API only: the
  vitals (`GET /api/patient/:pid/encounter/:eid/vital`, `AP6.59`) and the SOAP
  notes (`…/soap_note`, `AP6.56`). A vitals record shows the measurements it
  has, among blood pressure, pulse, respiration, temperature, oxygen
  saturation, weight, height and BMI, each with its unit as the API gives
  it, a decimal without its trailing zeros ("62.000000" is "62"), and
  leaves out an empty or zero one. A note shows its four parts. `404` (none
  recorded) says "No vitals recorded" or "No notes recorded"; `403` says
  the person may not view them, for that part only; `401` goes to sign in.
  A bad address says "No encounter was chosen" and calls nothing.
  **Not yet:** other forms and the encounter's header details (writing
  is in `UI8.10`, `UI8.11` and `UI8.17`). Evidence: `src/lib/notes.test.ts`, `e2e/patients.spec.ts`.

- **UI8.10** The encounter screen (`UI8.9`) has a **New SOAP Note** form
  with the four parts, each a labelled text area. Saving sends
  `POST /api/patient/:pid/encounter/:eid/soap_note` (`AP6.57`) with the
  session's form token in `x-csrf-token` (`AP6.126`), read from
  `/auth/session` just before, and only the parts that are not empty, trimmed
  (an empty part is absent, as the API takes it). A `400` shows the API's
  messages each as an alert; `403` says the person may not write notes;
  any other failure is as `UI8.47` says, the text kept. A saved note says
  "The note was saved.", empties the form, and shows in the list at once.
  The screen applies no length rule of its own: the API's (`AP6.57`) is the
  one. **Not yet:** editing a note (`PUT`, `AP6.58`), and writing vitals.
  Evidence: `src/lib/notes.test.ts`, `e2e/patients.spec.ts` (a refused and a
  saved note, with axe-core).

- **UI8.11** The encounter screen has a **New Vitals** form: blood pressure
  (systolic, diastolic), pulse, respiration, temperature, oxygen saturation,
  weight, height, and a note, each a labelled field. Saving sends
  `POST /api/patient/:pid/encounter/:eid/vital` (`AP6.60`), as `UI8.10` does
  for notes, with only the fields written, trimmed; the screen checks no
  number itself, so a word where a number belongs comes back as the API's
  refusal (`400`, shown as an alert). A saved record says "The vitals were
  saved.", empties the form, and shows in the list at once. **Not yet:** the
  units (the screen sends the numbers as the site's units, `units_of_measurement`),
  BMI and the circumferences, editing (`PUT`, `AP6.61`). Evidence:
  `src/lib/notes.test.ts`, `e2e/patients.spec.ts` (a refused and a saved
  record, with axe-core).

- **UI8.12** The demographics screen (`UI8.7`) lists the patient's **medical
  problems** (`GET /api/patient/:puuid/medical_problem`, `AP6.62`) and
  **medications** (`GET /api/patient/:pid/medication`, `AP6.71`), each entry as
  its title and, when it has a date, "(from)" or "(from – to)" in days. Each
  list says "None recorded" for `404` or an empty answer, says the person may
  not view it for `403` (that list only), and says it could not be read for
  any other failure. The same screen lists **surgeries**
  (`…/surgery`) and **dental issues** (`…/dental_issue`) the same way
  (`AP6.71`). Adding an entry is `UI8.18`, changing one `UI8.19`. Allergies are in
  `UI8.14`. Evidence: `src/lib/issues.test.ts`,
  `e2e/patients.spec.ts`.

- **UI8.13** The demographics screen lists the patient's **appointments**
  from `GET /api/patient/:pid/appointment` (`AP6.73`): when (date and start
  time to the minute), title, provider, facility, and status, the latest
  first (the API answers by number). `404` or an empty answer says "No
  appointments"; `403` says the person may not view them, for that list
  only; any other failure says they could not be read. The day view is
  `UI8.27`, the week view `UI8.30`, and deleting `UI8.29`. **Not yet:** the month
  view, and booking or changing an appointment. Evidence: `src/lib/appointments.test.ts`,
  `e2e/patients.spec.ts`.

- **UI8.14** The demographics screen lists the patient's **allergies** from
  FHIR `GET /fhir/AllergyIntolerance?patient=<uuid>` (`FH7`), through the
  session (`AP6.129`), not from `GET /api/patient/:puuid/allergy`, which
  answers `500` for almost every row as OpenEMR's does (`AP6.69`). Each
  entry is the substance, then " — " and its reactions when it has any, then
  its clinical status in brackets. The substance is the allergy's title as it was written, which the
  resource carries as its narrative (`text.div`, read as text, never as
  markup); without one, the resource's `code` as words: its text, else the
  first coding's display, else the first coding's code. The list says "None recorded", the person may not view it (`403`), or
  it could not be read, as `UI8.12`. Evidence: `src/lib/allergies.test.ts`,
  `e2e/patients.spec.ts`.

- **UI8.15** **New patient**, `/new-patient` (linked from the main
  navigation), enters a patient with `POST /api/patient` (`AP6.48`) through the
  session (`AP6.126`). It asks first name, last name, sex (Female, Male,
  UNK), and date of birth, each required by the page's own markup and by the
  API (`AP6.47`), then email, home phone, street, city, state, and postal
  code. Only what was written goes, trimmed. The page applies no rule of its
  own beyond "required"; the API's messages (`400`) show as alerts. On
  success (`201`) it opens the new patient's demographics (`UI8.7`) by the
  uuid the API returns; `403` says the person may not change patients; any
  other failure is as `UI8.47` says. **Not yet:** the rest of the registration form
  (`new_comprehensive.php`: insurance, employer, contacts, the layout-driven
  fields), duplicate checks (`new_search_popup.php`), and editing
  (`PUT`, `AP6.49`). Evidence: `src/lib/patient.test.ts`,
  `e2e/patients.spec.ts` (a refused and an entered patient, with axe-core).

- **UI8.16** **Edit patient**: the demographics screen (`UI8.7`) links "Edit"
  to the form of `UI8.15` with `?id=<uuid>`, which reads the patient
  (`AP6.46`), fills the fields, and saves with
  `PUT /api/patient/:puuid` (`AP6.49`) through the session, then returns to
  the demographics. The same fields and rules apply (the API's messages show
  as alerts; `403` says the person may not change patients). A field left
  empty is not sent, so it keeps its value: **the screen cannot clear a
  field yet**. The form follows the address: when that goes from one
  patient to a new patient (the "New Patient" link) or to another patient,
  the form MUST start again from what the address names, and an answer about
  a patient no longer named is not shown. While a named patient is read, and
  when they cannot be read, there MUST be no form, so that nothing is saved
  over the patient or entered as a duplicate: it says "No patient was
  chosen" for an `id` that is not a uuid (calling nothing), "No such
  patient" (`400`, `AP6.46`), that the person may not view patients
  (`403`), or that the patient could not be read. Saving MUST go to the
  patient the form was filled from. Evidence: `src/lib/patient.test.ts`
  (the messages), `e2e/patients.spec.ts` (a patient entered, then its city
  changed; "New Patient" pressed while editing; a late answer for the
  patient before; each reason for no form; with axe-core).

- **UI8.17** Each SOAP note of the encounter screen (`UI8.9`) has an **Edit
  note** button, which fills the form of `UI8.10` with the note's parts and
  names it "Edit SOAP Note"; saving sends
  `PUT /api/patient/:pid/encounter/:eid/soap_note/:sid` (`AP6.58`) through the
  session with the parts that are not empty. The API sets the four parts
  from the body alone (`AP6.58`), so **a part emptied here is cleared**. A
  Cancel button leaves the edit with nothing sent. The same messages
  apply as for a new note. Evidence: `src/lib/notes.test.ts`,
  `e2e/patients.spec.ts` (a note written, then rewritten, with axe-core).
- **UI8.18** Below each list of `UI8.12` is a form to add an entry, **New
  Medical Problem**, **New Medication**, **New Surgery** and **New Dental
  Issue**: title, begin date, end date and diagnosis code. A medical
  problem goes to `POST /api/patient/:puuid/medical_problem` (`AP6.66`),
  where title and begin date are required by the page's own markup and by
  the API; the others go to `POST /api/patient/:pid/medication`,
  `…/surgery` and `…/dental_issue` (`AP6.72`), where only the title is
  required and a date is sent as its day at `00:00:00`, the form that route
  takes. Each goes through the session (`AP6.126`) with only what was
  written, trimmed. The page applies no rule of its own beyond "required":
  the API's messages (`400`) show as alerts in that form; `403` says the
  person may not add entries of that kind; any other failure is as
  `UI8.47` says. A saved
  entry says so ("The medication was saved."), empties its form, and shows
  in its list at once. **Not yet:** choosing the diagnosis from the code
  sets (it is typed as `TYPE:CODE`, `AP6.64`), the other fields of
  `add_edit_issue.php`, and adding an allergy (`AP6.70`). Evidence:
  `src/lib/issues.test.ts`, `e2e/patients.spec.ts` (a refused problem, and
  an entry added to each list, with axe-core).
- **UI8.19** Each entry of the four lists (`UI8.12`) has an **Edit** button
  (named "Edit" and the entry's title), which fills that list's form
  (`UI8.18`) with the entry and names it "Edit Medical Problem" (or
  Medication, Surgery, Dental Issue); the dates fill as days, and a medical
  problem's diagnosis, which the API answers as a coding (`AP6.64`), as
  the `TYPE:CODE` parts joined by `;`. Saving sends
  `PUT /api/patient/:puuid/medical_problem/:muuid` (`AP6.67`) or
  `PUT /api/patient/:pid/<kind>/:id` (`AP6.72`) through the session. As the
  API has it, a medical problem's field left empty is not sent and keeps
  its value (**the screen cannot clear one yet**), while for the other
  kinds the four fields are set from the body, so **one emptied here is
  cleared**. Ending an entry is giving it an end date. Cancel leaves the
  edit with nothing sent. The messages are those of `UI8.18`. Deleting is
  `UI8.20`. Evidence: `src/lib/issues.test.ts`,
  `e2e/patients.spec.ts` (a problem ended, a medication renamed and its
  date cleared, an edit cancelled, with axe-core).
- **UI8.20** Each entry of the four lists also has a **Delete** button
  (named "Delete" and the entry's title). It sends nothing: it asks "Delete
  this entry?" beside the entry, with **Yes, delete** and **Keep**. Only
  "Yes, delete" sends `DELETE /api/patient/:puuid/medical_problem/:muuid`
  (`AP6.68`) or `DELETE /api/patient/:pid/<kind>/:id` (`AP6.72`) through the
  session, after which the list is read again; "Keep" leaves the entry. An
  entry deleted while it was being edited (`UI8.19`) leaves the edit. `403`
  says the person may not delete the entry; the other failures are as
  `UI8.18`, shown in that list's form. Evidence: `src/lib/issues.test.ts`,
  `e2e/patients.spec.ts` (a deletion declined, then two confirmed, with
  axe-core on the question).
- **UI8.21** Below the allergies (`UI8.14`) is a **New Allergy** form with
  the fields of `UI8.18`, only the title required, which sends
  `POST /api/patient/:puuid/allergy` (`AP6.70`) through the session and
  reads the list again from FHIR. Each allergy has a **Delete** button that
  asks first, as `UI8.20`, and then sends
  `DELETE /api/patient/:puuid/allergy/:auuid`, the uuid being the FHIR
  resource's id. `403` says the person may not change allergies; the other
  messages are as `UI8.18`. **Not yet:** the reaction, severity and
  comments, and changing an allergy (`PUT` answers `500`, `AP6.69`).
  Evidence: `src/lib/allergies.test.ts`, `e2e/patients.spec.ts` (a refused
  allergy, one added and shown by its title, then deleted, with axe-core).
- **UI8.22** The demographics screen lists the patient's **insurance**
  policies from `GET /api/patient/:puuid/insurance` (`AP6.102`), in the
  API's order: type ("Primary"), insurer, plan name, policy number, group
  number, and when it is in force ("from" or "from – to"). The record holds
  the insurer's number only, so its name is read from
  `GET /api/insurance_company/:iid` (`AP6.88`), once for each insurer. That
  route needs the ACL `acct/bill`, which a physician does not have: **for
  such a user the insurer's name is left empty**, the rest of the row
  shown (OpenEMR's demographics shows the name to anyone who may see the
  patient). An empty answer or `404` says "No insurance recorded"; `403`
  says the person may not view insurance, for that list only; any other
  failure says it could not be read. **Not yet:** the subscriber and
  copay, and adding, changing or swapping a policy (`AP6.104`–`AP6.107`).
  Evidence: `src/lib/insurance.test.ts` (the name read once for each
  insurer, and left out when refused), `e2e/patients.spec.ts` (a policy
  shown to a physician, without the name).
- **UI8.23** The demographics screen lists the patient's **prescriptions**
  from `GET /api/prescription?patient_uuid=<uuid>&source_table=prescriptions`
  (`AP6.81`): drug, directions (the dosage and unit, the route, and the
  interval, as their list titles, whatever is there), quantity, status
  (`active`, `completed` or `stopped`) and the day it was added, in the
  API's order. The route also answers the medication list entries that no
  prescription ties to; `source_table` leaves them out, as they are
  `UI8.12`'s medications. An empty answer says "No prescriptions"; `403`
  says the person may not view them, for that list only; any other
  failure says they could not be read. **Not yet:** writing a prescription
  (`AP6.83`); stopping one is `UI8.35`. Evidence:
  `src/lib/prescriptions.test.ts`, `e2e/patients.spec.ts` (a prescription
  shown, and a medication entry not repeated).
- **UI8.24** The demographics screen lists the patient's **immunizations**
  from FHIR `GET /fhir/Immunization?patient=<uuid>` (`FH7.50`), through the
  session (`AP6.129`), not from `GET /api/immunization` (`AP6.77`), which
  takes no patient and would send every patient's doses to the browser.
  Each dose is the vaccine (its `vaccineCode` as words, as `UI8.14` reads a
  code, or "Unknown"), the day given, the status as words ("Completed",
  "Not done", "Entered in error", `FH7.51`), and the lot number, the
  latest first. The list says "None recorded", the person may not view it
  (`403`), or it could not be read, as `UI8.12`. **Not yet:** recording a
  dose (FHIR writes are refused, `FH7`; the standard API has no write for
  immunizations). Evidence: `src/lib/immunizations.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.25** The demographics screen lists the patient's **employers** from
  `GET /api/patient/:puuid/employer` (`AP6.98`), in the API's order: name,
  occupation and industry (each its coded title, else as typed), city and
  state, and the dates ("from – to", "from", or "– to"). The list says
  "None recorded", the person may not view it (`403`), or it could not be
  read, as `UI8.12`. **Not yet:** changing an employer (the API has no
  write for it). Evidence: `src/lib/employers.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.26** The demographics screen lists the patient's **transactions**
  (referrals and the other `LBT` layouts) from
  `GET /api/patient/:pid/transaction` (`AP6.115`), whose `data` holds one
  element, the array of rows: type (OpenEMR's words for its layouts,
  "Referral" for `LBTref`, else the type as stored), the referral date, the
  reason (`body`), the diagnosis and the risk level, in the API's order.
  The list says "None recorded", the person may not view it (`403`), or it
  could not be read, as `UI8.12`. **Not yet:** the referring and referred
  providers (the API answers their user ids); adding a referral is
  `UI8.31`, changing one `UI8.36`. Evidence: `src/lib/transactions.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.27** The **calendar** (`/calendar?date=YYYY-MM-DD`, today in the
  browser's zone when the date is absent or not one) lists one day's
  appointments from `GET /api/appointment?date=` (`AP6.130`), earliest
  first: start time, patient (a link to the patient's demographics),
  title, provider, facility and status. Links move to the previous day,
  today and the next day, and a date field to any day. The list says "No
  appointments", the person may not view it (`403`), or it could not be
  read, as `UI8.12`. The main navigation links to it. **Not yet:** a
  repeating appointment shows on its first day only (`AP6.130`); months
  (the week is `UI8.30`), providers side by side, and making or moving
  an appointment (OpenEMR's `main/calendar/index.php`). Evidence:
  `src/lib/appointments.test.ts`, `e2e/patients.spec.ts`.
- **UI8.28** The demographics screen **opens an encounter** for the
  patient: a visit category, chosen from those the user may give
  (`GET /api/visit_category`, `AP6.131`), the class, the date of service
  (today when left empty) and the reason, sent as
  `POST /api/patient/:puuid/encounter` (`AP6.53`); the new encounter's
  screen (`UI8.9`) then opens. The class is chosen from the active
  `_ActEncounterCode` options (`GET /api/list/_ActEncounterCode`,
  `AP6.28`); a user who may not read lists (`lists/default`, which
  physicians lack) is not asked, and the class sent is `AMB`, the first
  of the list OpenEMR ships, as `interface/forms/newpatient/save.php`
  takes the first option when none is chosen and none is the default. A
  refusal is shown as `UI8.18`'s. A user who may not see the categories
  (`403`) is told so and given no form. **Not yet:** the facility, billing
  facility, provider, sensitivity, referral source and the other fields of
  OpenEMR's form (`forms/newpatient/`). Evidence:
  `src/lib/encounters.test.ts`, `e2e/patients.spec.ts`.
- **UI8.29** Each appointment of `UI8.13`'s list has a **Delete**
  button that asks first, as `UI8.20` does, and then sends
  `DELETE /api/patient/:pid/appointment/:eid` (`AP6.76`) and reads the
  list again; a refusal is shown under the list as `UI8.18`'s. This
  differs from OpenEMR for a repeating appointment: OpenEMR's
  `interface/main/calendar/add_edit_event.php` asks whether to delete
  this occurrence, the future ones, or all, where this deletes the whole
  series, the one row `AP6.76` knows. Evidence:
  `src/lib/appointments.test.ts`, `e2e/patients.spec.ts`.
- **UI8.30** The calendar's **week view** (`/calendar?date=YYYY-MM-DD&view=week`)
  shows the seven days from the Monday on or before the date, read as
  seven day filters of `AP6.130`, by day and then start time, with
  `UI8.27`'s columns after the date, which opens that day's view. Links
  move a week back or on, to this week, and between the views; any one
  day refused or unread answers for the week, as `UI8.27` says. The week
  starts on Monday, OpenEMR's default for `first_day_week`
  (`library/globals.inc.php`); a site or user that changes it is not
  followed, since no route reads that setting. Repeating appointments show
  on their first day only (`AP6.130`). The month view is `UI8.41`; providers
  side by side, for a day, `UI8.44`. Evidence: `src/lib/appointments.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.31** The demographics screen **adds a referral** under the
  transactions: the referral date (today to start), the reason, the
  referring and the receiving provider's NPI, the diagnosis and the risk
  level (OpenEMR's shipped `risklevel` list, `sql/database.sql`, its
  default `medium` first chosen), sent as
  `POST /api/patient/:pid/transaction` (`AP6.116`) with `type`
  `LBTref`; a field left empty is left out. The API asks the referrer by
  NPI, and one that names no user is stored as no referrer (`AP6.116`),
  so the form asks for the number where OpenEMR's own form
  (`interface/patient_file/transaction/add_transaction.php`) offers a
  list of users. `groupname` is the user's own group (`authProvider`,
  the session's `group`), as OpenEMR's form gives it. A refusal is shown as `UI8.18`'s; a saved referral
  clears the form and reads the list again. **Not yet:** the referral's
  other fields; the other transaction types are `UI8.39`, changing a
  referral `UI8.36`. Evidence: `src/lib/transactions.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.32** The demographics screen lists the patient's **laboratory
  results** from `GET /fhir/Observation?patient=&category=laboratory`
  (`FH7.65`, `FH7.66`, through the session, `AP6.129`): date, test, the
  value with its unit (or the coded answer's words, or the text), the
  reference range, the abnormal flag and the status, newest first. The
  standard API has no list of results. The list says "None recorded", the
  person may not view it (`403`), or it could not be read, as `UI8.12`.
  The statuses and ranges are those `FH7.67` gives, where OpenEMR's own
  answer differs. **Not yet:** results grouped by order or report, and the
  comments, specimens and trends of OpenEMR's `summary/labdata.php`.
  Evidence: `src/lib/labs.test.ts`, `e2e/patients.spec.ts`.
- **UI8.33** The **About** page (`/about`, linked from the main
  navigation) says the app is a rewrite in progress, not certified and not
  for real patient data (`W0.13`), and not affiliated with the OpenEMR
  project, and lists the version from `GET /api/version` (`AP6.22`),
  written as OpenEMR's `src/Services/SoftwareVersion.php` writes it
  (major.minor.patch, the tag, then `.` and the real patch when there is
  one), the database and access control versions, and the registration
  from `GET /api/product` (`AP6.23`) in words. A signed-out person is
  sent to sign in, since both routes need the session (`AP6.124`). **Not
  yet:** the manual, support and donation links of OpenEMR's
  `main/about_page.php`. Evidence: `src/lib/about.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.34** The encounter screen (`UI8.9`) shows the encounter's
  **details**, read from the patient's encounters (`AP6.51`) by its
  number: date, reason, category, class, facility and provider, or says
  there is no such encounter. **Change reason** opens a form that sends
  `PUT /api/patient/:puuid/encounter/:euuid` (`AP6.55`) with the reason
  (an empty one clears it) and, as `AP6.55` takes them from the body
  alone, the signed-in user's name and group (`authProvider`, from
  `/auth/session`), as OpenEMR's `interface/forms/newpatient/save.php`
  gives its own. A saved reason is read again; a refusal is shown as
  `UI8.18`'s. Amended by `UI8.37`, which changes the reason with the
  date, category and class. Evidence: `src/lib/encounters.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.35** Each prescription of `UI8.23`'s list that is not `stopped`
  has a **Stop** button that asks first, as `UI8.20` does, and then sends
  `DELETE /api/prescription/:uuid?patient_uuid=<uuid>` (`AP6.84`), naming
  the patient so that another patient's prescription is refused, and reads
  the list again: the prescription stays, `stopped`. A refusal is shown
  under the list as `UI8.18`'s. This differs from OpenEMR in two ways.
  OpenEMR's list (`templates/prescription/general_list.html.twig`) has a
  **Delete** that removes the row and the medication list entries of the
  same name (`library/deletedrug.php`); and its form's "Currently Active"
  box, unticked, stores `active` as `-1`
  (`controllers/C_Prescription.class.php`), where `AP6.84` stores `0`.
  Both read as inactive. Evidence: `src/lib/prescriptions.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.36** Each referral (`LBTref`) of `UI8.26`'s list has a
  **Change** button that opens `UI8.31`'s fields filled from the row (the
  NPIs empty, as the list gives user ids, not NPIs) and sends
  `PUT /api/transaction/:tid` (`AP6.117`) with the fields written,
  trimmed. The form says that a field left empty keeps its value, as
  `AP6.117` ignores an empty one. `AP6.117` also changes only a field the
  transaction already has, so after saving the list is read again, and a
  field written that the saved row does not hold (date, reason, diagnosis
  or risk level) is named as not changed; with none, the form closes. When
  the list cannot be read again, or lacks the row, nothing is said to be
  unchanged: the form says the change was saved but could not be read back. A
  refusal is shown as `UI8.18`'s. **Differs from OpenEMR:** OpenEMR's
  form (`interface/patient_file/transaction/add_transaction.php`) writes
  every field of the layout on a change, adding one the transaction lacks
  (`REPLACE INTO lbt_data`) and deleting one left empty. Evidence:
  `src/lib/transactions.test.ts`, `e2e/patients.spec.ts`.
- **UI8.37** The encounter screen's **Change encounter** (replacing
  `UI8.34`'s change of reason) opens a form filled from the encounter:
  the date of service, the visit category (`AP6.131`'s, with the
  encounter's own kept first when that list leaves it out), the class
  (`AP6.28`'s active `_ActEncounterCode` options) and the reason. A list
  that cannot be read leaves its field out, as `UI8.28` does. It sends
  `AP6.55` the reason (an empty one clears it), and the date, category
  and class only when changed, so a field not touched is not written
  again, with the user and group as `UI8.34` sends them. `AP6.55` drops
  the date without `encounters/date_a` and says nothing, so the encounter
  is read again, and a field sent that it does not hold is named as not
  changed, with the date's reason; when it cannot be read again, the screen
  says that, and that the encounter was saved. **Not yet:** the facility and provider,
  whose lists wait on the decision recorded in `tasks.md`, and the other
  fields of OpenEMR's form (`interface/forms/newpatient/common.php`).
  Evidence: `src/lib/encounters.test.ts` (a date that did not take),
  `e2e/patients.spec.ts` (date, category and reason changed).
- **UI8.38** The demographics screen shows the patient's **most recent
  vitals**, as OpenEMR's `interface/patient_file/summary/vitals_fragment.php`
  shows its newest vitals form ("Most recent vitals from:" and the time),
  read from `GET /fhir/Observation?patient=&category=vital-signs`
  (`FH7.60`, `FH7.61`, through the session, `AP6.129`): the measurements
  taken at the newest time any was, each named as FHIR names it, blood
  pressure as systolic/diastolic with its unit (a part not recorded written
  "–"), the others as a quantity
  with its unit. The standard API has vitals only encounter by encounter
  (`AP6.59`). The vital signs panel, which has no value of its own, is
  left out, as is each measurement not recorded (`FH7.60` answers one for
  every field of a form, with a data-absent reason). "No vitals have been
  documented.", OpenEMR's words, when none was; `403` and a failure as
  `UI8.12`. **Differs from OpenEMR:** a newer form that recorded nothing
  is passed over, where OpenEMR shows it, empty. The vitals over time
  (OpenEMR's `encounter/trend_form.php`) are `UI8.42`. Evidence:
  `src/lib/vitals.test.ts`, `e2e/patients.spec.ts`.
- **UI8.39** Under `UI8.31`'s form, the demographics screen **adds a
  transaction of another type**: Patient Request (`LBTptreq`), Physician
  Request (`LBTphreq`), Legal (`LBTlegal`) or Billing (`LBTbill`), each
  with its one field, the required **Details** (`body`), as OpenEMR's
  shipped layouts give them (`sql/database.sql`, `layout_options`). It
  sends `POST /api/patient/:pid/transaction` (`AP6.116`) with the type,
  the details trimmed and the user's own group, as `UI8.31` does. The
  list shows the details in its reason column. A saved transaction clears
  the details and reads the list again; a refusal is shown as `UI8.18`'s.
  Changing one is `UI8.40`. **Not yet:** a site's own layouts. Evidence: `src/lib/transactions.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.40** Each transaction of `UI8.39`'s types in `UI8.26`'s list has
  a **Change** button that opens its **Details** filled from the row and
  sends `PUT /api/transaction/:tid` (`AP6.117`) with `body`, trimmed;
  the field is required, as `AP6.117` ignores an empty value. The list
  is read again; details the saved row does not hold are named as not
  changed, or the change as not read back, as `UI8.36` does, and otherwise
  the form closes. A refusal is
  shown as `UI8.18`'s. Evidence: `src/lib/transactions.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.41** The calendar's **month view**
  (`/calendar?date=YYYY-MM-DD&view=month`) lists the appointments of the
  month the date is in, read as one day filter of `AP6.130` for each of
  its days, by day and then start time, with `UI8.30`'s columns, the date
  opening that day's view. Links move a month back or on, to this month,
  and to the day and week views of the date; each view links to the other
  two. Any one day refused or unread answers for the month, as `UI8.30`
  says. **Differs from OpenEMR:** OpenEMR's month
  (`templates/calendar/default/views/month/ajax_template.html.twig`) is a
  grid of weeks, one per provider, each day linking to its day view; this
  is a list, as the week view is. **Not yet:** providers side by side, and
  a route that reads a month at once rather than day by day. Evidence:
  `src/lib/appointments.test.ts`, `e2e/patients.spec.ts`.
- **UI8.42** The **vitals** page (`/vitals?id=<patient uuid>`, linked as
  "View all vitals" under `UI8.38`'s summary) tabulates the patient's
  vitals over time, as OpenEMR's
  `interface/patient_file/encounter/trend_form.php` lists every vitals
  form: a row for each time any measurement was recorded, newest first,
  headed by its date and time, and a column for each measurement ever
  recorded, in the order first met, each value written as `UI8.38` writes
  it; a time with nothing recorded has no row. It is read from
  `GET /fhir/Observation?patient=&category=vital-signs` (`FH7.60`). A link
  returns to the demographics. "No vitals have been documented.", `403`
  and a failure as `UI8.38`; an id that is not a uuid says no patient was
  chosen. The graph of one measurement is `UI8.43`. Evidence:
  `src/lib/vitals.test.ts`,  `e2e/patients.spec.ts`.
- **UI8.43** The vitals page (`UI8.42`) has a **Graph** button for each
  measurement that shows, and on a second press hides, a line chart of it
  over time, oldest to newest left to right, each recorded time placed by
  its date between the first and the last (equal steps when a time cannot
  be read), with its lowest and highest values marked; blood pressure
  draws two lines, systolic solid and diastolic dashed. A pressure with one
  part not recorded (`UI8.38`'s "–") MUST have that part on neither line and
  the other on its own, as OpenEMR's `library/ajax/graphs.php` keeps a
  column for each; its title writes the missing part "–". The chart is an
  image named by the measurement, how many readings it holds and its
  range, and a caption gives its first and last times; the table stays
  as the chart's text. OpenEMR draws its graph of one measurement with
  dygraphs from `library/ajax/graphs.php`; this one is drawn in the page,
  with no library. Each reading is a dot whose title, shown on pointing at it, gives its time and value ("2025-03-04 09:35: 120/80"), as dygraphs shows a point's value; the table gives the same to a keyboard or a screen reader. Evidence: `src/lib/vitals.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.44** The calendar's day view (`UI8.27`) has **By Provider**
  (`&by=provider`), which shows the day's appointments as a table for
  each provider, side by side, as OpenEMR's day view
  (`templates/calendar/default/views/day/ajax_template.html.twig`) gives
  each provider a column: providers by name, appointments with no provider
  last under "No provider", each table with the time, patient, title and
  status. Moving a day keeps it; **One List** returns to `UI8.27`'s single
  table. **Differs from OpenEMR:** only the providers with an appointment
  that day are shown, since the provider list needs `admin/users` (the
  decision recorded in `tasks.md`); OpenEMR shows every chosen provider,
  with empty time slots. Evidence: `src/lib/appointments.test.ts`,
  `e2e/patients.spec.ts`.
- **UI8.45** The main navigation links **Audit Log Tamper**
  (`/reports/audit-tamper`, `AU5.15`) only for a user who passes
  `admin`/`super`, as OpenEMR's menu offers it
  (`interface/main/tabs/menu/menus/standard.json`, its `acl_req`), asked
  of `GET /auth/acl/admin/super` on each page, since a sign-in or a
  sign-out changes the answer; any failure hides it. The page still refuses
  anyone else (`AU5.14`). Evidence: `src/lib/auth.test.ts`,
  `e2e/audit.spec.ts`.
- **UI8.46** **Typed text is not lost without asking.** A form that holds
  text typed and not saved (other than what it started with, space around a
  value aside) MUST NOT have it replaced by an **Edit** or **Change** button
  of another entry (`UI8.17`, `UI8.19`, `UI8.36`, `UI8.40`), nor be left for
  another address, until the person agrees to "You have unsaved changes. Do
  you want to proceed without saving?", OpenEMR's words; declining keeps the
  page and the text. Closing or reloading the browser's page asks in the
  browser's own words. Nothing is asked when nothing is unsaved, after a save,
  on Cancel, or when the address stays the same. It covers the forms of
  `UI8.10`, `UI8.11`, `UI8.15`, `UI8.16`, `UI8.18`, `UI8.21`, `UI8.28`,
  `UI8.31`, `UI8.36`, `UI8.37`, `UI8.39` and `UI8.40`. OpenEMR asks the
  same when a tab or the chart is closed
  (`interface/main/tabs/js/tabs_view_model.js`, `tabClose`,
  `patientChartCanClose`) and when the browser leaves
  (`interface/patient_file/summary/demographics_full.php`), for pages that
  set `somethingChanged`; and, in other words, when an edited SOAP note is
  cancelled or its tab closed
  (`interface/forms/soap/templates/soap_form.twig`,
  `src/Tabs/TabsWrapper.php`). **Differs from OpenEMR:** its vitals,
  encounter and transaction forms do not ask, and these do; and Cancel here
  gives the text up without asking, as the person has just said so.
  Evidence: `src/lib/unsaved.test.ts`, `e2e/patients.spec.ts` (a note kept
  from an Edit button, a link and the closing of the page, then given up).
- **UI8.47** **What a change that did not land says.** Only a `401`, from
  `/auth/session` or the route, MUST be read as signed out. A form with typed
  text then stays, with its text, and says that the person is signed out,
  that nothing was changed, and to sign in again in another window; a button
  with nothing typed (a deletion, or stopping a prescription) goes to sign
  in. When `/auth/session` fails otherwise, nothing is sent, and the message
  is that the service cannot be reached. Once the change is sent, `404` (not
  found), `409` (a conflict), `413` (too long) and any other `4xx` each say
  that nothing was changed and why; a `5xx`, no answer, or a success that
  does not say what it made says that the change may or may not have been
  saved and to check before sending it again, since a second one could
  repeat it. `400` and `403` are as each screen says. **Differs from
  OpenEMR:** when its session has ended it goes to sign in without asking
  about unsaved changes (`authLoginScreen` in `library/auth.inc.php` sets
  `top.timed_out`); here the text stays on the screen. Evidence: `src/lib/api.test.ts`,
  `src/lib/auth.test.ts`, `e2e/patients.spec.ts` (a note kept through a
  `500` and a `401` of the session and a `500` of the route, then saved).

## Inventory

A row is **planned** unless it says what is **built**, and by which
requirement. "API" names the routes under `/api` (standard REST, `AP6`)
or `/fhir` (`FH7`) that the screen calls or would call; **no API yet**
means none is written.

### Shell and sign-in

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Sign-in, password change, MFA | `login/login.php`, `main/pwd_expires_alert.php`, `usergroup/mfa_*.php` | `POST /auth/login`, `/auth/password` and `/auth/mfa` (`AC4`), enrolment included |
| Main frame, tabs, menu | `main/tabs/main.php`, `main/tabs/menu_json.php`, `main/main_screen.php` | no API yet (the menu follows the user's ACL) |
| About, product information | `main/about_page.php`, `main/main_info.php` | `GET /api/version`, `GET /api/product`; **built** (`UI8.33`) |
| Dated reminders, own notes | `main/dated_reminders/`, `main/onotes/` | no API yet |

### Finding people

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Patient finder (dynamic and select) | `main/finder/dynamic_finder.php`, `patient_select.php` | `GET /patient`; **built** (`UI8.6`), without opening a chart |
| Multiple-patient finder | `main/finder/multi_patients_finder.php` | `GET /patient` |
| Document finder | `main/finder/document_select.php` | `GET /patient/:puuid/document` |
| New patient | `new/new.php`, `new_comprehensive.php`, `new_search_popup.php` | `POST /patient`; basic form **built** (`UI8.15`) |
| Duplicates, merge | `patient_file/manage_dup_patients.php`, `merge_patients.php` | no API yet |

### The patient's chart

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Demographics (summary and full) | `patient_file/summary/demographics.php`, `demographics_full.php` | `GET/PUT /patient/:puuid`; read **built** (`UI8.7`), the basic fields editable (`UI8.16`) |
| Medical problems, allergies, medications, surgeries, dental | `summary/stats.php`, `stats_full.php`, `add_edit_issue.php` | `/patient/:puuid/medical_problem`, `/allergy`, `/medication`, `/surgery`, `/dental_issue`; problems and medications read **built** (`UI8.12`), entries added (`UI8.18`) changed (`UI8.19`) and deleted (`UI8.20`), allergies read **built** from FHIR (`UI8.14`), added and deleted (`UI8.21`) |
| Insurance | `summary/insurance_edit.php`, `practice/ins_list.php`, `ins_search.php` | `/patient/:puuid/insurance`, `/insurance_company`; read **built** (`UI8.22`) |
| Immunizations | `summary/immunizations.php`, `shot_record.php` | `/immunization`, `/fhir/Immunization`; read **built** from FHIR (`UI8.24`) |
| Notes to the patient | `summary/pnotes.php`, `pnotes_full.php` | `/patient/:pid/message` |
| Laboratory data | `summary/labdata.php` | `/fhir/Observation`, `/fhir/DiagnosticReport`; results listed **built** (`UI8.32`) |
| Advance directives | `summary/advancedirectives.php` | `/fhir/Observation` |
| Amendments, disclosures | `summary/list_amendments.php`, `record_disclosure.php` | no API yet |
| Reminders | `summary/clinical_reminders_fragment.php`, `patient_reminders_fragment.php`, `patient_file/reminder/patient_reminders.php` | no API yet |
| History and social needs | `patient_file/history/history.php`, `history_sdoh_widget.php` | no API yet for writes |
| Questionnaires and patient-reported outcomes | `patient_file/assessment/fhir_assessments.php`, `easipro/pro.php` | `/fhir/Questionnaire`, `/fhir/QuestionnaireResponse` |
| Patient report | `patient_file/report/patient_report.php` | no API yet |
| Vitals | `summary/vitals_fragment.php` | `/fhir/Observation?category=vital-signs`; the most recent and the history **built** (`UI8.38`, `UI8.42`) |
| Patient portal login | `summary/create_portallogin.php` | no API yet |
| Letters, labels, education | `patient_file/letter.php`, `label.php`, `barcode_label.php`, `addr_label.php`, `education.php` | no API yet |
| Transactions (referrals) | `patient_file/transaction/` | `/patient/:pid/transaction`; read **built** (`UI8.26`), adding a referral **built** (`UI8.31`) |
| Documents | `main/display_documents.php`, `controller.php?document` | `/patient/:pid/document` |
| Delete, void | `patient_file/deleter.php`, `void_dialog.php` | the matching `DELETE` routes |

### Encounters and forms

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Encounter list and header | `patient_file/encounter/forms.php`, `encounter_top.php`, `encounter_bottom.php`, `patient_file/history/encounters.php` | `/patient/:puuid/encounter`; list **built** (`UI8.8`) |
| New encounter | `forms/newpatient/` | `POST /patient/:puuid/encounter`, `GET /visit_category`; basic form **built** (`UI8.28`) |
| SOAP note | `forms/soap/` | `/patient/:pid/encounter/:eid/soap_note`; read **built** (`UI8.9`), write **built** (`UI8.10`) |
| Vitals form | `forms/vitals/` | `/patient/:pid/encounter/:eid/vital`; read **built** (`UI8.9`), write **built** (`UI8.11`) |
| Layout-based forms (LBF) | `forms/LBF/`, `super/edit_layout.php` | no API yet |
| Other forms: care plan, clinical notes, review of systems, physical exam, SDOH, PHQ-9, GAD-7, eye, procedure order, fee sheet, track anything, and the rest of the `forms/` directory | `forms/*` | each form's own route, by form; most have no API yet |
| Coding and the fee sheet | `encounter/coding.php`, `encounter/load_form.php`, `patient_file/printed_fee_sheet.php`, `forms/fee_sheet/`, `encounter/find_code_*.php` | no API yet (`BL9`) |
| Issues of an encounter | `patient_file/problem_encounter.php` | no API yet |

### Scheduling

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Calendar | `main/calendar/index.php`, `add_edit_event.php`, `find_appt_popup.php` | `/appointment`, `/patient/:pid/appointment`, `/fhir/Appointment`; a patient's list **built** (`UI8.13`), one day **built** (`UI8.27`), deleting **built** (`UI8.29`), one week **built** (`UI8.30`) |
| Holidays | `main/holidays/import_holidays.php` | no API yet |
| Patient tracker (flow board) | `patient_tracker/patient_tracker.php` | no API yet |
| Therapy groups | `therapy_groups/` | no API yet |

### Messages and orders

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Messages | `main/messages/messages.php` | `/patient/:pid/message` |
| Trusted (Direct) messages | `main/messages/trusted-messages.php` | no API yet (`IO10`) |
| Authorizations | `main/authorizations/authorizations.php` | no API yet |
| Fax and scan | `fax/faxq.php` | no API yet |
| Batch communication | `batchcom/batchcom.php` | no API yet |
| Portal dashboard | `portal/patient/provider` | no API yet |
| Dicom viewer | `library/dicom_frame.php` | no API yet |
| Chart tracker | `custom/chart_tracker.php` | no API yet |
| Patient app submissions | `main/patient_app_submissions.php` | no API yet (held writes, `FH7`) |
| Procedure orders and results | `orders/` | `/procedure`, `/fhir/ServiceRequest`, `/fhir/DiagnosticReport` |
| Prescriptions, drugs | `drugs/`, `eRx*.php` | `/prescription`, `/drug`; a patient's prescriptions read and stopped **built** (`UI8.23`, `UI8.35`) |

### Billing

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Billing manager, claims, EDI, ERA, statements, day sheets, payments | `billing/`, `patient_file/front_payment*.php`, `pos_checkout*.php` | no API yet (`BL9`) |

### Reports

| Screen | OpenEMR source | API |
| --- | --- | --- |
| The reports listed in `reports/` (patient list, appointments, encounters, collections, inventory, clinical, CQM, AMC, immunization, referrals, prescriptions, audit tamper report, and the rest) | `reports/*.php` | no API yet (`CQ11`, `AU5`) |
| Blank demographics form | `patient_file/summary/demographics_print.php` | no API yet |
| Log viewer, eRx log | `logview/logview.php`, `logview/erx_logview.php` | no API yet (`AU5`) |

### Administration

| Screen | OpenEMR source | API |
| --- | --- | --- |
| Users, groups, ACL | `usergroup/usergroup_admin.php`, `user_admin.php`, `adminacl.php` | `/user` (read only); no API yet for writes |
| Facilities | `usergroup/facilities.php`, `facility_admin.php` | `/facility` |
| Address book | `usergroup/addrbook_list.php`, `addrbook_edit.php` | `/practitioner` |
| Globals, lists, layouts, document templates, questionnaires | `super/*.php` | no API yet |
| Codes and code sets | `patient_file/encounter/superbill_custom_full.php`, `code_systems/dataloads_ajax.php` | no API yet |
| Forms administration, track configuration | `forms_admin/forms_admin.php`, `forms/track_anything/create.php` | no API yet |
| Practice settings | `controller.php?practice_settings` | no API yet |
| Clinical rules and alerts | `super/rules/index.php` | no API yet (`CQ11`) |
| API clients | `smart/admin-client.php` | no API yet |
| Export and import | `main/ippf_export.php`, `custom/export_xml.php`, `custom/import_xml.php` | no API yet |
| Email test | `usergroup/email_send_test.php` | no API yet |
| Background services | `reports/background_services.php` | `/background_service` |
| Modules, webhooks, product registration | `modules/`, `webhooks/`, `product_registration/` | no API yet |
| Language and translation | `language/` | `TR13` |

## Not yet decided

- The list of Lily components each screen is built from. `tasks.md` names the
  finder (`svelte-data-grid`, `svelte-filter`) and demographics
  (`svelte-headless-identifiers`); the rest are chosen with each screen.
- Whether the tabbed main frame is kept or replaced by routes with one
  window per page (the tabs hold state across screens, which a route
  design must replace).
