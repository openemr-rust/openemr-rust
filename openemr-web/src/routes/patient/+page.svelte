<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { addressLines, editPage, readPatient, UUID, type Patient } from "#lib/patient.ts";
  import { displayName } from "#lib/patients.ts";
  import { dayOf, listEncounters, type Encounter } from "#lib/encounters.ts";
  import { addAllergy, listAllergies, removeAllergy, type Allergy } from "#lib/allergies.ts";
  import { addIssue, addProblem, blankProblem, draftOf, listIssues, listProblems, period, removeIssue, removeProblem, updateIssue, updateProblem, type Issue } from "#lib/issues.ts";
  import { listAppointments, providerOf, startOf, type Appointment } from "#lib/appointments.ts";
  import { encounterPage } from "#lib/notes.ts";
  import { inForce, listInsurance, typeOf, type Policy } from "#lib/insurance.ts";
  import { directions, listPrescriptions, type Prescription } from "#lib/prescriptions.ts";
  import { listImmunizations, type Dose } from "#lib/immunizations.ts";
  import { listTransactions, typeOf as transactionType, type Transaction } from "#lib/transactions.ts";
  import { industryOf, listEmployers, occupationOf, periodOf, placeOf, type Employer } from "#lib/employers.ts";
  import { Button, DateInput, ErrorMessage, Field, Form, Table, TextInput } from "@lilydesignsystem/svelte-headless";

  let patient: Patient | null = $state(null);
  let message = $state("");
  let forbidden = $state(false);
  // null: not read yet; "denied": the user may not see encounters.
  type Listing = Issue[] | "denied" | "unavailable" | null;
  // The four lists of UI8.12, each with the words of its form (UI8.18).
  const KINDS = [
    { key: "medical_problem", edit: "Edit Medical Problem", heading: "Medical Problems", fresh: "New Medical Problem", add: "Add medical problem", saved: "The medical problem was saved.", denied: "You do not have permission to add medical problems." },
    { key: "medication", edit: "Edit Medication", heading: "Medications", fresh: "New Medication", add: "Add medication", saved: "The medication was saved.", denied: "You do not have permission to add medications." },
    { key: "surgery", edit: "Edit Surgery", heading: "Surgeries", fresh: "New Surgery", add: "Add surgery", saved: "The surgery was saved.", denied: "You do not have permission to add surgeries." },
    { key: "dental_issue", edit: "Edit Dental Issue", heading: "Dental Issues", fresh: "New Dental Issue", add: "Add dental issue", saved: "The dental issue was saved.", denied: "You do not have permission to add dental issues." },
  ] as const;
  type Key = (typeof KINDS)[number]["key"];
  const each = <T,>(make: () => T): Record<Key, T> => ({
    medical_problem: make(),
    medication: make(),
    surgery: make(),
    dental_issue: make(),
  });
  let lists: Record<Key, Listing> = $state(each(() => null));
  let allergies: Allergy[] | "denied" | "unavailable" | null = $state(null);
  let transactions: Transaction[] | "denied" | "unavailable" | null = $state(null);
  let employers: Employer[] | "denied" | "unavailable" | null = $state(null);
  let doses: Dose[] | "denied" | "unavailable" | null = $state(null);
  let prescriptions: Prescription[] | "denied" | "unavailable" | null = $state(null);
  let policies: Policy[] | "denied" | "unavailable" | null = $state(null);
  let appointments: Appointment[] | "denied" | "unavailable" | null = $state(null);
  let encounters: Encounter[] | "denied" | "unavailable" | null = $state(null);

  onMount(async () => {
    const id = page.url.searchParams.get("id") ?? "";
    if (!UUID.test(id)) {
      message = "No patient was chosen.";
      return;
    }
    const reply = await readPatient(id);
    if (reply.kind === "done") {
      patient = reply.value;
      await Promise.all(KINDS.map(({ key }) => read(key)));
      const allergic = await listAllergies(id);
      allergies = allergic.kind === "done" ? allergic.value : allergic.kind === "forbidden" ? "denied" : "unavailable";
      const dealt = await listTransactions(reply.value.pid);
      transactions = dealt.kind === "done" ? dealt.value : dealt.kind === "forbidden" ? "denied" : "unavailable";
      const working = await listEmployers(id);
      employers = working.kind === "done" ? working.value : working.kind === "forbidden" ? "denied" : "unavailable";
      const given = await listImmunizations(id);
      doses = given.kind === "done" ? given.value : given.kind === "forbidden" ? "denied" : "unavailable";
      const written = await listPrescriptions(id);
      prescriptions = written.kind === "done" ? written.value : written.kind === "forbidden" ? "denied" : "unavailable";
      const insured = await listInsurance(id);
      policies = insured.kind === "done" ? insured.value : insured.kind === "forbidden" ? "denied" : "unavailable";
      const booked = await listAppointments(reply.value.pid);
      appointments = booked.kind === "done" ? booked.value : booked.kind === "forbidden" ? "denied" : "unavailable";
      const found = await listEncounters(id);
      encounters = found.kind === "done" ? found.value : found.kind === "forbidden" ? "denied" : "unavailable";
    } else if (reply.kind === "signed-out") {
      await goto("/login");
    } else if (reply.kind === "forbidden") {
      forbidden = true;
    } else if (reply.kind === "refused") {
      message = "No such patient.";
    } else {
      message = "The service cannot be reached. Try again shortly.";
    }
  });

  /** Read one of the four lists again. */
  async function read(key: Key) {
    if (!patient) {
      return;
    }
    const reply = key === "medical_problem" ? await listProblems(patient.uuid) : await listIssues(patient.pid, key);
    lists[key] = reply.kind === "done" ? reply.value : reply.kind === "forbidden" ? "denied" : "unavailable";
  }

  // The entries being written, one form for each list (UI8.18).
  let drafts = $state(each(blankProblem));
  let refusals: Record<Key, string[]> = $state(each(() => []));
  let recorded: Record<Key, boolean> = $state(each(() => false));
  let recording: Record<Key, boolean> = $state(each(() => false));
  // The entry being changed in each list, when one is (UI8.19).
  let changing: Record<Key, Issue | null> = $state(each(() => null));

  function change(key: Key, issue: Issue) {
    changing[key] = issue;
    drafts[key] = draftOf(issue);
    recorded[key] = false;
    refusals[key] = [];
  }

  // The entry a person asked to delete, until they confirm or cancel (UI8.20).
  let removing: Record<Key, Issue | null> = $state(each(() => null));

  async function remove(key: Key) {
    const issue = removing[key];
    if (!patient || !issue) {
      return;
    }
    refusals[key] = [];
    recorded[key] = false;
    const sent =
      key === "medical_problem"
        ? await removeProblem(patient.uuid, issue.uuid ?? "")
        : await removeIssue(patient.pid, key, issue.id);
    removing[key] = null;
    if (sent.kind === "done") {
      if (changing[key]?.id === issue.id) {
        cancel(key);
      }
      await read(key);
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      refusals[key] = ["You do not have permission to delete this entry."];
    } else if (sent.kind === "refused") {
      refusals[key] = sent.messages;
    } else {
      refusals[key] = ["The service cannot be reached. Try again shortly."];
    }
  }

  // The allergy being written, and the one a person asked to delete (UI8.21).
  let allergen = $state(blankProblem());
  let allergyRefusals: string[] = $state([]);
  let allergySaved = $state(false);
  let allergyBusy = $state(false);
  let dropping: string | null = $state(null);

  async function allergic(remove: string | null) {
    if (!patient) {
      return;
    }
    allergyBusy = true;
    allergySaved = false;
    allergyRefusals = [];
    const sent = remove === null ? await addAllergy(patient.uuid, allergen) : await removeAllergy(patient.uuid, remove);
    allergyBusy = false;
    dropping = null;
    if (sent.kind === "done") {
      if (remove === null) {
        allergen = blankProblem();
        allergySaved = true;
      }
      const again = await listAllergies(patient.uuid);
      allergies = again.kind === "done" ? again.value : again.kind === "forbidden" ? "denied" : "unavailable";
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      allergyRefusals = ["You do not have permission to change allergies."];
    } else if (sent.kind === "refused") {
      allergyRefusals = sent.messages;
    } else {
      allergyRefusals = ["The service cannot be reached. Try again shortly."];
    }
  }

  function cancel(key: Key) {
    changing[key] = null;
    drafts[key] = blankProblem();
    refusals[key] = [];
  }

  function send(key: Key, patient: Patient) {
    const [draft, issue] = [drafts[key], changing[key]];
    if (key === "medical_problem") {
      return issue ? updateProblem(patient.uuid, issue.uuid ?? "", draft) : addProblem(patient.uuid, draft);
    }
    return issue ? updateIssue(patient.pid, key, issue.id, draft) : addIssue(patient.pid, key, draft);
  }

  async function record(key: Key, denied: string) {
    if (!patient) {
      return;
    }
    recording[key] = true;
    recorded[key] = false;
    refusals[key] = [];
    const sent = await send(key, patient);
    recording[key] = false;
    if (sent.kind === "done") {
      drafts[key] = blankProblem();
      changing[key] = null;
      recorded[key] = true;
      await read(key);
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      refusals[key] = [denied];
    } else if (sent.kind === "refused") {
      refusals[key] = sent.messages;
    } else {
      refusals[key] = ["The service cannot be reached. Try again shortly."];
    }
  }

  const phones = (p: Patient): [string, string | null][] => [
    ["Home Phone", p.phone_home],
    ["Mobile Phone", p.phone_cell],
    ["Work Phone", p.phone_biz],
  ];
</script>

<svelte:head>
  <title>{patient ? displayName(patient) : i18n.xl("Demographics")} · OpenEMR Rust</title>
</svelte:head>

<h1>{patient ? displayName(patient) : i18n.xl("Demographics")}</h1>
<p><a href="/patients">{i18n.xl("Patient Finder")}</a></p>
{#if forbidden}
  <p role="alert">{i18n.xl("You do not have permission to view patients.")}</p>
{:else if message}
  <p role="alert">{i18n.xl(message)}</p>
{:else if patient}
  <p><a href={editPage(patient.uuid)}>{i18n.xl("Edit")}</a></p>
  <dl>
    <dt>{i18n.xl("ID")}</dt>
    <dd>{patient.pubpid}</dd>
    {#if patient.title}
      <dt>{i18n.xl("Title")}</dt>
      <dd>{patient.title}</dd>
    {/if}
    <dt>{i18n.xl("Date of Birth")}</dt>
    <dd>{patient.DOB ?? ""}</dd>
    <dt>{i18n.xl("Sex")}</dt>
    <dd>{patient.sex ?? ""}</dd>
    {#each phones(patient) as [name, number] (name)}
      {#if number}
        <dt>{i18n.xl(name)}</dt>
        <dd>{number}</dd>
      {/if}
    {/each}
    {#if patient.email}
      <dt>{i18n.xl("Email")}</dt>
      <dd>{patient.email}</dd>
    {/if}
    {#if addressLines(patient).length > 0}
      <dt>{i18n.xl("Address")}</dt>
      <dd>
        {#each addressLines(patient) as line (line)}
          <div>{line}</div>
        {/each}
      </dd>
    {/if}
    {#if patient.language}
      <dt>{i18n.xl("Language")}</dt>
      <dd>{patient.language}</dd>
    {/if}
  </dl>
  <h2>{i18n.xl("Employer")}</h2>
  {#if employers === "denied"}
    <p>{i18n.xl("You do not have permission to view this list.")}</p>
  {:else if employers === "unavailable"}
    <p role="alert">{i18n.xl("The list could not be read.")}</p>
  {:else if employers && employers.length === 0}
    <p>{i18n.xl("None recorded")}</p>
  {:else if employers}
    <Table label={i18n.xl("Employer")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Name")}</th>
          <th scope="col">{i18n.xl("Occupation")}</th>
          <th scope="col">{i18n.xl("Industry")}</th>
          <th scope="col">{i18n.xl("City")}</th>
          <th scope="col">{i18n.xl("Dates")}</th>
        </tr>
      </thead>
      <tbody>
        {#each employers as employer (employer.uuid)}
          <tr>
            <td>{employer.name ?? ""}</td>
            <td>{occupationOf(employer)}</td>
            <td>{industryOf(employer)}</td>
            <td>{placeOf(employer)}</td>
            <td>{periodOf(employer)}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
  {#each KINDS as kind (kind.key)}
    {@const list = lists[kind.key]}
    <h2>{i18n.xl(kind.heading)}</h2>
    {#if list === "denied"}
      <p>{i18n.xl("You do not have permission to view this list.")}</p>
    {:else if list === "unavailable"}
      <p role="alert">{i18n.xl("The list could not be read.")}</p>
    {:else if list && list.length === 0}
      <p>{i18n.xl("None recorded")}</p>
    {:else if list}
      <ul>
        {#each list as issue (issue.id)}
          <li>
            <span>{issue.title ?? ""}{period(issue) ? ` (${period(issue)})` : ""}</span>
            <Button type="button" aria-label={`${i18n.xl("Edit")} ${issue.title ?? ""}`} onclick={() => change(kind.key, issue)}>{i18n.xl("Edit")}</Button>
            {#if removing[kind.key]?.id === issue.id}
              <span role="group" aria-label={`${i18n.xl("Delete")} ${issue.title ?? ""}`}>
                {i18n.xl("Delete this entry?")}
                <Button type="button" onclick={() => remove(kind.key)}>{i18n.xl("Yes, delete")}</Button>
                <Button type="button" onclick={() => (removing[kind.key] = null)}>{i18n.xl("Keep")}</Button>
              </span>
            {:else}
              <Button type="button" aria-label={`${i18n.xl("Delete")} ${issue.title ?? ""}`} onclick={() => (removing[kind.key] = issue)}>{i18n.xl("Delete")}</Button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {@const naming = i18n.xl(changing[kind.key] ? kind.edit : kind.fresh)}
    <h3>{naming}</h3>
    <Form label={naming} onsubmit={() => record(kind.key, kind.denied)}>
      <Field label={i18n.xl("Title")} inputId={`${kind.key}-title`} required>
        <TextInput id={`${kind.key}-title`} label={i18n.xl("Title")} autocomplete="off" required bind:value={drafts[kind.key].title} />
      </Field>
      <Field label={i18n.xl("Begin Date")} inputId={`${kind.key}-begdate`} required={kind.key === "medical_problem"}>
        <DateInput id={`${kind.key}-begdate`} label={i18n.xl("Begin Date")} required={kind.key === "medical_problem"} bind:value={drafts[kind.key].begdate} />
      </Field>
      <Field label={i18n.xl("End Date")} inputId={`${kind.key}-enddate`}>
        <DateInput id={`${kind.key}-enddate`} label={i18n.xl("End Date")} bind:value={drafts[kind.key].enddate} />
      </Field>
      <Field label={i18n.xl("Diagnosis Code")} inputId={`${kind.key}-diagnosis`}>
        <TextInput id={`${kind.key}-diagnosis`} label={i18n.xl("Diagnosis Code")} autocomplete="off" bind:value={drafts[kind.key].diagnosis} />
      </Field>
      {#each refusals[kind.key] as refusal (refusal)}
        <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
      {/each}
      {#if recorded[kind.key]}
        <p role="status">{i18n.xl(kind.saved)}</p>
      {/if}
      <Button type="submit" disabled={recording[kind.key]}>{changing[kind.key] ? i18n.xl("Save") : i18n.xl(kind.add)}</Button>
      {#if changing[kind.key]}
        <Button type="button" onclick={() => cancel(kind.key)}>{i18n.xl("Cancel")}</Button>
      {/if}
    </Form>
  {/each}
  <h2>{i18n.xl("Allergies")}</h2>
  {#if allergies === "denied"}
    <p>{i18n.xl("You do not have permission to view this list.")}</p>
  {:else if allergies === "unavailable"}
    <p role="alert">{i18n.xl("The list could not be read.")}</p>
  {:else if Array.isArray(allergies) && allergies.length === 0}
    <p>{i18n.xl("None recorded")}</p>
  {:else if Array.isArray(allergies)}
    <ul>
      {#each allergies as allergy (allergy.id)}
        <li>
          <span>{allergy.substance}{allergy.reactions.length > 0 ? ` — ${allergy.reactions.join(", ")}` : ""}{allergy.status ? ` (${allergy.status})` : ""}</span>
          {#if dropping === allergy.id}
            <span role="group" aria-label={`${i18n.xl("Delete")} ${allergy.substance}`}>
              {i18n.xl("Delete this entry?")}
              <Button type="button" onclick={() => allergic(allergy.id)}>{i18n.xl("Yes, delete")}</Button>
              <Button type="button" onclick={() => (dropping = null)}>{i18n.xl("Keep")}</Button>
            </span>
          {:else}
            <Button type="button" aria-label={`${i18n.xl("Delete")} ${allergy.substance}`} onclick={() => (dropping = allergy.id)}>{i18n.xl("Delete")}</Button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  <h3>{i18n.xl("New Allergy")}</h3>
  <Form label={i18n.xl("New Allergy")} onsubmit={() => allergic(null)}>
    <Field label={i18n.xl("Title")} inputId="allergy-title" required>
      <TextInput id="allergy-title" label={i18n.xl("Title")} autocomplete="off" required bind:value={allergen.title} />
    </Field>
    <Field label={i18n.xl("Begin Date")} inputId="allergy-begdate">
      <DateInput id="allergy-begdate" label={i18n.xl("Begin Date")} bind:value={allergen.begdate} />
    </Field>
    <Field label={i18n.xl("End Date")} inputId="allergy-enddate">
      <DateInput id="allergy-enddate" label={i18n.xl("End Date")} bind:value={allergen.enddate} />
    </Field>
    <Field label={i18n.xl("Diagnosis Code")} inputId="allergy-diagnosis">
      <TextInput id="allergy-diagnosis" label={i18n.xl("Diagnosis Code")} autocomplete="off" bind:value={allergen.diagnosis} />
    </Field>
    {#each allergyRefusals as refusal (refusal)}
      <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
    {/each}
    {#if allergySaved}
      <p role="status">{i18n.xl("The allergy was saved.")}</p>
    {/if}
    <Button type="submit" disabled={allergyBusy}>{i18n.xl("Add allergy")}</Button>
  </Form>
  <h2>{i18n.xl("Immunizations")}</h2>
  {#if doses === "denied"}
    <p>{i18n.xl("You do not have permission to view this list.")}</p>
  {:else if doses === "unavailable"}
    <p role="alert">{i18n.xl("The list could not be read.")}</p>
  {:else if doses && doses.length === 0}
    <p>{i18n.xl("None recorded")}</p>
  {:else if doses}
    <Table label={i18n.xl("Immunizations")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Vaccine")}</th>
          <th scope="col">{i18n.xl("Date")}</th>
          <th scope="col">{i18n.xl("Status")}</th>
          <th scope="col">{i18n.xl("Lot Number")}</th>
        </tr>
      </thead>
      <tbody>
        {#each doses as dose (dose.id)}
          <tr>
            <td>{dose.vaccine}</td>
            <td>{dose.date}</td>
            <td>{i18n.xl(dose.status)}</td>
            <td>{dose.lot}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
  <h2>{i18n.xl("Prescriptions")}</h2>
  {#if prescriptions === "denied"}
    <p>{i18n.xl("You do not have permission to view prescriptions.")}</p>
  {:else if prescriptions === "unavailable"}
    <p role="alert">{i18n.xl("The prescriptions could not be read.")}</p>
  {:else if prescriptions && prescriptions.length === 0}
    <p>{i18n.xl("No prescriptions")}</p>
  {:else if prescriptions}
    <Table label={i18n.xl("Prescriptions")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Drug")}</th>
          <th scope="col">{i18n.xl("Directions")}</th>
          <th scope="col">{i18n.xl("Quantity")}</th>
          <th scope="col">{i18n.xl("Status")}</th>
          <th scope="col">{i18n.xl("Date")}</th>
        </tr>
      </thead>
      <tbody>
        {#each prescriptions as prescription (prescription.uuid)}
          <tr>
            <td>{prescription.drug ?? ""}</td>
            <td>{directions(prescription)}</td>
            <td>{prescription.quantity ?? ""}</td>
            <td>{i18n.xl(prescription.status ?? "")}</td>
            <td>{(prescription.date_added ?? "").slice(0, 10)}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
  <h2>{i18n.xl("Insurance")}</h2>
  {#if policies === "denied"}
    <p>{i18n.xl("You do not have permission to view insurance.")}</p>
  {:else if policies === "unavailable"}
    <p role="alert">{i18n.xl("The insurance could not be read.")}</p>
  {:else if policies && policies.length === 0}
    <p>{i18n.xl("No insurance recorded")}</p>
  {:else if policies}
    <Table label={i18n.xl("Insurance")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Type")}</th>
          <th scope="col">{i18n.xl("Insurer")}</th>
          <th scope="col">{i18n.xl("Plan Name")}</th>
          <th scope="col">{i18n.xl("Policy Number")}</th>
          <th scope="col">{i18n.xl("Group Number")}</th>
          <th scope="col">{i18n.xl("Effective Date")}</th>
        </tr>
      </thead>
      <tbody>
        {#each policies as policy (policy.uuid)}
          <tr>
            <td>{i18n.xl(typeOf(policy))}</td>
            <td>{policy.insurer ?? ""}</td>
            <td>{policy.plan_name ?? ""}</td>
            <td>{policy.policy_number ?? ""}</td>
            <td>{policy.group_number ?? ""}</td>
            <td>{inForce(policy)}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
  <h2>{i18n.xl("Transactions")}</h2>
  {#if transactions === "denied"}
    <p>{i18n.xl("You do not have permission to view this list.")}</p>
  {:else if transactions === "unavailable"}
    <p role="alert">{i18n.xl("The list could not be read.")}</p>
  {:else if transactions && transactions.length === 0}
    <p>{i18n.xl("None recorded")}</p>
  {:else if transactions}
    <Table label={i18n.xl("Transactions")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Type")}</th>
          <th scope="col">{i18n.xl("Date")}</th>
          <th scope="col">{i18n.xl("Reason")}</th>
          <th scope="col">{i18n.xl("Diagnosis")}</th>
          <th scope="col">{i18n.xl("Risk Level")}</th>
        </tr>
      </thead>
      <tbody>
        {#each transactions as transaction, n (transaction.form_id ?? `none-${n}`)}
          <tr>
            <td>{i18n.xl(transactionType(transaction))}</td>
            <td>{transaction.refer_date ?? ""}</td>
            <td>{transaction.body ?? ""}</td>
            <td>{transaction.refer_diag ?? ""}</td>
            <td>{transaction.refer_risk_level ?? ""}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
  <h2>{i18n.xl("Appointments")}</h2>
  {#if appointments === "denied"}
    <p>{i18n.xl("You do not have permission to view appointments.")}</p>
  {:else if appointments === "unavailable"}
    <p role="alert">{i18n.xl("The appointments could not be read.")}</p>
  {:else if Array.isArray(appointments) && appointments.length === 0}
    <p>{i18n.xl("No appointments")}</p>
  {:else if Array.isArray(appointments)}
    <Table label={i18n.xl("Appointments")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("When")}</th>
          <th scope="col">{i18n.xl("Title")}</th>
          <th scope="col">{i18n.xl("Provider")}</th>
          <th scope="col">{i18n.xl("Facility")}</th>
          <th scope="col">{i18n.xl("Status")}</th>
        </tr>
      </thead>
      <tbody>
        {#each appointments as appointment (appointment.pc_eid)}
          <tr>
            <td>{startOf(appointment)}</td>
            <td>{appointment.pc_title ?? ""}</td>
            <td>{providerOf(appointment)}</td>
            <td>{appointment.facility_name ?? ""}</td>
            <td>{appointment.pc_apptstatus ?? ""}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
  <h2>{i18n.xl("Encounters")}</h2>
  {#if encounters === "denied"}
    <p>{i18n.xl("You do not have permission to view encounters.")}</p>
  {:else if encounters === "unavailable"}
    <p role="alert">{i18n.xl("The encounters could not be read.")}</p>
  {:else if encounters && encounters.length === 0}
    <p>{i18n.xl("No encounters")}</p>
  {:else if encounters}
    <Table label={i18n.xl("Encounters")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Date")}</th>
          <th scope="col">{i18n.xl("Reason")}</th>
          <th scope="col">{i18n.xl("Class")}</th>
          <th scope="col">{i18n.xl("Category")}</th>
          <th scope="col">{i18n.xl("Facility")}</th>
          <th scope="col">{i18n.xl("Provider")}</th>
        </tr>
      </thead>
      <tbody>
        {#each encounters as encounter (encounter.euuid)}
          <tr>
            <td><a href={encounterPage(patient.uuid, patient.pid, encounter.eid)}>{dayOf(encounter.date)}</a></td>
            <td>{encounter.reason ?? ""}</td>
            <td>{encounter.class_title ?? ""}</td>
            <td>{encounter.pc_catname ?? ""}</td>
            <td>{encounter.facility_name ?? ""}</td>
            <td>{encounter.provider_username ?? ""}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
{/if}
