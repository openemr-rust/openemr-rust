<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { addressLines, editPage, readPatient, unreadOf, UUID, type Patient } from "#lib/patient.ts";
  import { displayName } from "#lib/patients.ts";
  import { dayOf, listEncounters, type Encounter } from "#lib/encounters.ts";
  import { addAllergy, listAllergies, removeAllergy, type Allergy } from "#lib/allergies.ts";
  import { addIssue, addProblem, blankProblem, draftOf, listIssues, listProblems, period, removeIssue, removeProblem, updateIssue, updateProblem, type Issue } from "#lib/issues.ts";
  import { listAppointments, providerOf, removeAppointment, startOf, type Appointment } from "#lib/appointments.ts";
  import { encounterPage } from "#lib/notes.ts";
  import { inForce, listInsurance, typeOf, type Policy } from "#lib/insurance.ts";
  import { directions, listPrescriptions, stopPrescription, stoppable, type Prescription } from "#lib/prescriptions.ts";
  import { listImmunizations, type Dose } from "#lib/immunizations.ts";
  import { listLabResults, type LabResult } from "#lib/labs.ts";
  import { latestVitals, vitalsPage, whenOf, type Reading } from "#lib/vitals.ts";
  import { isOther, listTransactions, savedRow, typeOf as transactionType, type Transaction } from "#lib/transactions.ts";
  import ChangeDetails from "#lib/ChangeDetails.svelte";
  import NewReferral from "#lib/NewReferral.svelte";
  import NewTransaction from "#lib/NewTransaction.svelte";
  import ChangeReferral from "#lib/ChangeReferral.svelte";
  import { industryOf, listEmployers, occupationOf, periodOf, placeOf, type Employer } from "#lib/employers.ts";
  import { refusalOf, shown, type Shown } from "#lib/api.ts";
  import { differs, hold, mayReplace, type Ask } from "#lib/unsaved.ts";
  import Listing from "#lib/Listing.svelte";
  import NewEncounter from "#lib/NewEncounter.svelte";
  import { Button, DateInput, ErrorMessage, Field, Form, Table, TextInput } from "@lilydesignsystem/svelte-headless";

  let patient: Patient | null = $state(null);
  let message = $state("");
  // null: not read yet; "denied": the user may not see encounters.
  type Listing = Shown<Issue>;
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
  let allergies: Shown<Allergy> = $state(null);
  let transactions: Shown<Transaction> = $state(null);
  // The transaction whose change form is open (UI8.36, UI8.40).
  let referralChanging: Transaction | null = $state(null);

  const ask: Ask = (question) => confirm(i18n.xl(question));

  /** Opens a transaction's change form, asking first when it replaces one with unsaved text (UI8.46). */
  function changeTransaction(transaction: Transaction) {
    if (referralChanging?.form_id !== transaction.form_id && mayReplace("transaction", ask)) {
      referralChanging = transaction;
    }
  }

  /** Reads the transactions again, and answers the one being changed, if it could be read. */
  async function rereadChanged(): Promise<Transaction | undefined> {
    const changed = referralChanging?.form_id;
    transactions = shown(await listTransactions(patient?.pid ?? 0));
    return savedRow(transactions, changed);
  }
  let employers: Shown<Employer> = $state(null);
  let doses: Shown<Dose> = $state(null);
  let labs: Shown<LabResult> = $state(null);
  let vitals: Shown<Reading> = $state(null);
  let prescriptions: Shown<Prescription> = $state(null);
  let policies: Shown<Policy> = $state(null);
  let appointments: Shown<Appointment> = $state(null);
  let encounters: Shown<Encounter> = $state(null);

  onMount(async () => {
    const id = page.url.searchParams.get("id") ?? "";
    if (!UUID.test(id)) {
      message = "No patient was chosen.";
      return;
    }
    const reply = await readPatient(id);
    if (reply.kind === "done") {
      patient = reply.value;
      const { pid } = reply.value;
      // The lists are read side by side; each is shown as soon as it comes.
      await Promise.all([
        ...KINDS.map(({ key }) => read(key)),
        listAllergies(id).then((r) => (allergies = shown(r))),
        listTransactions(pid).then((r) => (transactions = shown(r))),
        listEmployers(id).then((r) => (employers = shown(r))),
        listImmunizations(id).then((r) => (doses = shown(r))),
        listLabResults(id).then((r) => (labs = shown(r))),
        latestVitals(id).then((r) => (vitals = shown(r))),
        listPrescriptions(id).then((r) => (prescriptions = shown(r))),
        listInsurance(id).then((r) => (policies = shown(r))),
        listAppointments(pid).then((r) => (appointments = shown(r))),
        listEncounters(id).then((r) => (encounters = shown(r))),
      ]);
    } else if (reply.kind === "signed-out") {
      await goto("/login");
    } else {
      message = unreadOf(reply);
    }
  });

  /** Read one of the four lists again. */
  async function read(key: Key) {
    if (!patient) {
      return;
    }
    const reply = key === "medical_problem" ? await listProblems(patient.uuid) : await listIssues(patient.pid, key);
    lists[key] = shown(reply);
  }

  // The entries being written, one form for each list (UI8.18).
  let drafts = $state(each(blankProblem));
  // What each form started with, to know what is typed and not saved (UI8.46).
  const starts = each(blankProblem);
  onMount(() => {
    const held = KINDS.map(({ key }) => hold(key, () => differs(drafts[key], starts[key])));
    held.push(hold("allergy", () => differs(allergen, blankProblem())));
    return () => held.forEach((free) => free());
  });
  let refusals: Record<Key, string[]> = $state(each(() => []));
  let recorded: Record<Key, boolean> = $state(each(() => false));
  let recording: Record<Key, boolean> = $state(each(() => false));
  // The entry being changed in each list, when one is (UI8.19).
  let changing: Record<Key, Issue | null> = $state(each(() => null));

  function change(key: Key, issue: Issue) {
    if (!mayReplace(key, ask)) {
      return;
    }
    changing[key] = issue;
    drafts[key] = draftOf(issue);
    starts[key] = draftOf(issue);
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
    } else {
      refusals[key] = refusalOf(sent, "You do not have permission to delete this entry.");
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
      allergies = shown(again);
    } else if (sent.kind === "signed-out" && remove !== null) {
      await goto("/login");
    } else {
      allergyRefusals = refusalOf(sent, "You do not have permission to change allergies.");
    }
  }

  // The prescription a person asked to stop, until they confirm or keep it (UI8.35).
  let stopping: string | null = $state(null);
  let prescriptionRefusals: string[] = $state([]);

  async function stop(uuid: string) {
    if (!patient) {
      return;
    }
    prescriptionRefusals = [];
    const sent = await stopPrescription(patient.uuid, uuid);
    stopping = null;
    if (sent.kind === "done") {
      prescriptions = shown(await listPrescriptions(patient.uuid));
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else {
      prescriptionRefusals = refusalOf(sent, "You do not have permission to stop prescriptions.");
    }
  }

  // The appointment a person asked to delete, until they confirm or keep it (UI8.29).
  let unbooking: number | null = $state(null);
  let appointmentRefusals: string[] = $state([]);

  async function unbook(eid: number) {
    if (!patient) {
      return;
    }
    appointmentRefusals = [];
    const sent = await removeAppointment(patient.pid, eid);
    unbooking = null;
    if (sent.kind === "done") {
      appointments = shown(await listAppointments(patient.pid));
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else {
      appointmentRefusals = refusalOf(sent, "You do not have permission to delete appointments.");
    }
  }

  function cancel(key: Key) {
    changing[key] = null;
    drafts[key] = blankProblem();
    starts[key] = blankProblem();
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
      starts[key] = blankProblem();
      changing[key] = null;
      recorded[key] = true;
      await read(key);
    } else {
      refusals[key] = refusalOf(sent, denied);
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
{#if message}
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
  <Listing heading={i18n.xl("Employer")} list={employers}>
    {#snippet rows(employers)}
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
    {/snippet}
  </Listing>
  {#each KINDS as kind (kind.key)}
    {const list = $derived(lists[kind.key])}
    <Listing heading={i18n.xl(kind.heading)} {list}>
      {#snippet rows(list)}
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
      {/snippet}
    </Listing>
    {const naming = $derived(i18n.xl(changing[kind.key] ? kind.edit : kind.fresh))}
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
  <Listing heading={i18n.xl("Allergies")} list={allergies}>
    {#snippet rows(allergies)}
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
    {/snippet}
  </Listing>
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
  <Listing heading={i18n.xl("Immunizations")} list={doses}>
    {#snippet rows(doses)}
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
    {/snippet}
  </Listing>
  <Listing heading={i18n.xl("Vitals")} list={vitals} denied="You do not have permission to view vitals." failed="The vitals could not be read." empty="No vitals have been documented.">
    {#snippet rows(vitals)}
      <p>{i18n.xl("Most recent vitals from:")} {whenOf(vitals[0]?.date ?? "")}</p>
      <Table label={i18n.xl("Vitals")}>
        <thead>
          <tr>
            <th scope="col">{i18n.xl("Measurement")}</th>
            <th scope="col">{i18n.xl("Value")}</th>
          </tr>
        </thead>
        <tbody>
          {#each vitals as reading (reading.id)}
            <tr>
              <td>{reading.name}</td>
              <td>{reading.value}</td>
            </tr>
          {/each}
        </tbody>
      </Table>
      <p><a href={vitalsPage(patient?.uuid ?? "")}>{i18n.xl("View all vitals")}</a></p>
    {/snippet}
  </Listing>
  <Listing heading={i18n.xl("Laboratory Results")} list={labs} denied="You do not have permission to view laboratory results." failed="The laboratory results could not be read.">
    {#snippet rows(labs)}
      <Table label={i18n.xl("Laboratory Results")}>
        <thead>
          <tr>
            <th scope="col">{i18n.xl("Date")}</th>
            <th scope="col">{i18n.xl("Test")}</th>
            <th scope="col">{i18n.xl("Result")}</th>
            <th scope="col">{i18n.xl("Range")}</th>
            <th scope="col">{i18n.xl("Abnormal")}</th>
            <th scope="col">{i18n.xl("Status")}</th>
          </tr>
        </thead>
        <tbody>
          {#each labs as lab (lab.id)}
            <tr>
              <td>{lab.date}</td>
              <td>{lab.test}</td>
              <td>{lab.value}</td>
              <td>{lab.range}</td>
              <td>{i18n.xl(lab.flag)}</td>
              <td>{i18n.xl(lab.status)}</td>
            </tr>
          {/each}
        </tbody>
      </Table>
    {/snippet}
  </Listing>
  <Listing heading={i18n.xl("Prescriptions")} list={prescriptions} denied="You do not have permission to view prescriptions." failed="The prescriptions could not be read." empty="No prescriptions">
    {#snippet rows(prescriptions)}
      <Table label={i18n.xl("Prescriptions")}>
        <thead>
          <tr>
            <th scope="col">{i18n.xl("Drug")}</th>
            <th scope="col">{i18n.xl("Directions")}</th>
            <th scope="col">{i18n.xl("Quantity")}</th>
            <th scope="col">{i18n.xl("Status")}</th>
            <th scope="col">{i18n.xl("Date")}</th>
            <th scope="col">{i18n.xl("Actions")}</th>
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
              <td>
                {#if !stoppable(prescription)}
                  <!-- Already stopped: nothing to do. -->
                {:else if stopping === prescription.uuid}
                  <span role="group" aria-label={`${i18n.xl("Stop")} ${prescription.drug ?? ""}`}>
                    {i18n.xl("Stop this prescription?")}
                    <Button type="button" onclick={() => stop(prescription.uuid)}>{i18n.xl("Yes, stop")}</Button>
                    <Button type="button" onclick={() => (stopping = null)}>{i18n.xl("Keep")}</Button>
                  </span>
                {:else}
                  <Button type="button" aria-label={`${i18n.xl("Stop")} ${prescription.drug ?? ""}`} onclick={() => (stopping = prescription.uuid)}>{i18n.xl("Stop")}</Button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </Table>
    {/snippet}
  </Listing>
  {#each prescriptionRefusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  <Listing heading={i18n.xl("Insurance")} list={policies} denied="You do not have permission to view insurance." failed="The insurance could not be read." empty="No insurance recorded">
    {#snippet rows(policies)}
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
    {/snippet}
  </Listing>
  <Listing heading={i18n.xl("Transactions")} list={transactions}>
    {#snippet rows(transactions)}
      <Table label={i18n.xl("Transactions")}>
        <thead>
          <tr>
            <th scope="col">{i18n.xl("Type")}</th>
            <th scope="col">{i18n.xl("Date")}</th>
            <th scope="col">{i18n.xl("Reason")}</th>
            <th scope="col">{i18n.xl("Diagnosis")}</th>
            <th scope="col">{i18n.xl("Risk Level")}</th>
            <th scope="col">{i18n.xl("Actions")}</th>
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
              <td>
                {#if (transaction.title === "LBTref" || isOther(transaction)) && transaction.form_id !== null}
                  <Button type="button" aria-label={`${i18n.xl("Change")} ${transaction.body ?? ""}`} onclick={() => changeTransaction(transaction)}>{i18n.xl("Change")}</Button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </Table>
    {/snippet}
  </Listing>
  {#if referralChanging}
    {#key referralChanging.form_id}
      {#if referralChanging.title === "LBTref"}
        <ChangeReferral transaction={referralChanging} onsaved={rereadChanged} oncancel={() => (referralChanging = null)} />
      {:else}
        <ChangeDetails transaction={referralChanging} onsaved={rereadChanged} oncancel={() => (referralChanging = null)} />
      {/if}
    {/key}
  {/if}
  <NewReferral pid={patient.pid} onsaved={async () => {
    transactions = shown(await listTransactions(patient?.pid ?? 0));
  }} />
  <NewTransaction pid={patient.pid} onsaved={async () => {
    transactions = shown(await listTransactions(patient?.pid ?? 0));
  }} />
  <Listing heading={i18n.xl("Appointments")} list={appointments} denied="You do not have permission to view appointments." failed="The appointments could not be read." empty="No appointments">
    {#snippet rows(appointments)}
      <Table label={i18n.xl("Appointments")}>
        <thead>
          <tr>
            <th scope="col">{i18n.xl("When")}</th>
            <th scope="col">{i18n.xl("Title")}</th>
            <th scope="col">{i18n.xl("Provider")}</th>
            <th scope="col">{i18n.xl("Facility")}</th>
            <th scope="col">{i18n.xl("Status")}</th>
            <th scope="col">{i18n.xl("Actions")}</th>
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
              <td>
                {#if unbooking === appointment.pc_eid}
                  <span role="group" aria-label={`${i18n.xl("Delete")} ${appointment.pc_title ?? ""}`}>
                    {i18n.xl("Delete this appointment?")}
                    <Button type="button" onclick={() => unbook(appointment.pc_eid)}>{i18n.xl("Yes, delete")}</Button>
                    <Button type="button" onclick={() => (unbooking = null)}>{i18n.xl("Keep")}</Button>
                  </span>
                {:else}
                  <Button type="button" aria-label={`${i18n.xl("Delete")} ${appointment.pc_title ?? ""}`} onclick={() => (unbooking = appointment.pc_eid)}>{i18n.xl("Delete")}</Button>
                {/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </Table>
    {/snippet}
  </Listing>
  {#each appointmentRefusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  <Listing heading={i18n.xl("Encounters")} list={encounters} denied="You do not have permission to view encounters." failed="The encounters could not be read." empty="No encounters">
    {#snippet rows(encounters)}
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
              <td><a href={encounterPage(patient?.uuid ?? "", patient?.pid ?? 0, encounter.eid)}>{dayOf(encounter.date)}</a></td>
              <td>{encounter.reason ?? ""}</td>
              <td>{encounter.class_title ?? ""}</td>
              <td>{encounter.pc_catname ?? ""}</td>
              <td>{encounter.facility_name ?? ""}</td>
              <td>{encounter.provider_username ?? ""}</td>
            </tr>
          {/each}
        </tbody>
      </Table>
    {/snippet}
  </Listing>
  <NewEncounter {patient} />
{/if}
