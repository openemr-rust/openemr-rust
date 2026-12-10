<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { addressLines, editPage, readPatient, UUID, type Patient } from "#lib/patient.ts";
  import { displayName } from "#lib/patients.ts";
  import { dayOf, listEncounters, type Encounter } from "#lib/encounters.ts";
  import { listAllergies, type Allergy } from "#lib/allergies.ts";
  import { addProblem, blankProblem, listIssues, listMedications, listProblems, period, type Issue } from "#lib/issues.ts";
  import { listAppointments, providerOf, startOf, type Appointment } from "#lib/appointments.ts";
  import { encounterPage } from "#lib/notes.ts";
  import { Button, DateInput, ErrorMessage, Field, Form, Table, TextInput } from "@lilydesignsystem/svelte-headless";

  let patient: Patient | null = $state(null);
  let message = $state("");
  let forbidden = $state(false);
  // null: not read yet; "denied": the user may not see encounters.
  let problems: Issue[] | "denied" | "unavailable" | null = $state(null);
  let medications: Issue[] | "denied" | "unavailable" | null = $state(null);
  let surgeries: Issue[] | "denied" | "unavailable" | null = $state(null);
  let dentals: Issue[] | "denied" | "unavailable" | null = $state(null);
  let allergies: Allergy[] | "denied" | "unavailable" | null = $state(null);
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
      const [issues, drugs, cuts, teeth] = await Promise.all([
        listProblems(id),
        listMedications(reply.value.pid),
        listIssues(reply.value.pid, "surgery"),
        listIssues(reply.value.pid, "dental_issue"),
      ]);
      const shape = (r: typeof issues): Issue[] | "denied" | "unavailable" =>
        r.kind === "done" ? r.value : r.kind === "forbidden" ? "denied" : "unavailable";
      surgeries = shape(cuts);
      dentals = shape(teeth);
      problems = issues.kind === "done" ? issues.value : issues.kind === "forbidden" ? "denied" : "unavailable";
      medications = drugs.kind === "done" ? drugs.value : drugs.kind === "forbidden" ? "denied" : "unavailable";
      const allergic = await listAllergies(id);
      allergies = allergic.kind === "done" ? allergic.value : allergic.kind === "forbidden" ? "denied" : "unavailable";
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

  // The new medical problem being written (UI8.18).
  let draft = $state(blankProblem());
  let refusals: string[] = $state([]);
  let recorded = $state(false);
  let recording = $state(false);

  async function record() {
    if (!patient) {
      return;
    }
    recording = true;
    recorded = false;
    refusals = [];
    const sent = await addProblem(patient.uuid, draft);
    recording = false;
    if (sent.kind === "done") {
      draft = blankProblem();
      recorded = true;
      const again = await listProblems(patient.uuid);
      problems = again.kind === "done" ? again.value : again.kind === "forbidden" ? "denied" : "unavailable";
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      refusals = ["You do not have permission to add medical problems."];
    } else if (sent.kind === "refused") {
      refusals = sent.messages;
    } else {
      refusals = ["The service cannot be reached. Try again shortly."];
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
  {#each [["Medical Problems", problems], ["Medications", medications], ["Surgeries", surgeries], ["Dental Issues", dentals]] as [heading, list] (heading)}
    <h2>{i18n.xl(String(heading))}</h2>
    {#if list === "denied"}
      <p>{i18n.xl("You do not have permission to view this list.")}</p>
    {:else if list === "unavailable"}
      <p role="alert">{i18n.xl("The list could not be read.")}</p>
    {:else if Array.isArray(list) && list.length === 0}
      <p>{i18n.xl("None recorded")}</p>
    {:else if Array.isArray(list)}
      <ul>
        {#each list as issue (issue.id)}
          <li>{issue.title ?? ""}{period(issue) ? ` (${period(issue)})` : ""}</li>
        {/each}
      </ul>
    {/if}
    {#if heading === "Medical Problems"}
      <h3>{i18n.xl("New Medical Problem")}</h3>
      <Form label={i18n.xl("New Medical Problem")} onsubmit={record}>
        <Field label={i18n.xl("Title")} inputId="mp-title" required>
          <TextInput id="mp-title" label={i18n.xl("Title")} autocomplete="off" required bind:value={draft.title} />
        </Field>
        <Field label={i18n.xl("Begin Date")} inputId="mp-begdate" required>
          <DateInput id="mp-begdate" label={i18n.xl("Begin Date")} required bind:value={draft.begdate} />
        </Field>
        <Field label={i18n.xl("End Date")} inputId="mp-enddate">
          <DateInput id="mp-enddate" label={i18n.xl("End Date")} bind:value={draft.enddate} />
        </Field>
        <Field label={i18n.xl("Diagnosis Code")} inputId="mp-diagnosis">
          <TextInput id="mp-diagnosis" label={i18n.xl("Diagnosis Code")} autocomplete="off" bind:value={draft.diagnosis} />
        </Field>
        {#each refusals as refusal (refusal)}
          <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
        {/each}
        {#if recorded}
          <p role="status">{i18n.xl("The medical problem was saved.")}</p>
        {/if}
        <Button type="submit" disabled={recording}>{i18n.xl("Add medical problem")}</Button>
      </Form>
    {/if}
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
          {allergy.substance}{allergy.reactions.length > 0 ? ` — ${allergy.reactions.join(", ")}` : ""}{allergy.status ? ` (${allergy.status})` : ""}
        </li>
      {/each}
    </ul>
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
