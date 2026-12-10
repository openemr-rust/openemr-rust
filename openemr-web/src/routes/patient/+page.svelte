<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { addressLines, editPage, readPatient, UUID, type Patient } from "#lib/patient.ts";
  import { displayName } from "#lib/patients.ts";
  import { dayOf, listEncounters, type Encounter } from "#lib/encounters.ts";
  import { listAllergies, type Allergy } from "#lib/allergies.ts";
  import { addIssue, addProblem, blankProblem, listIssues, listProblems, period, type Issue } from "#lib/issues.ts";
  import { listAppointments, providerOf, startOf, type Appointment } from "#lib/appointments.ts";
  import { encounterPage } from "#lib/notes.ts";
  import { Button, DateInput, ErrorMessage, Field, Form, Table, TextInput } from "@lilydesignsystem/svelte-headless";

  let patient: Patient | null = $state(null);
  let message = $state("");
  let forbidden = $state(false);
  // null: not read yet; "denied": the user may not see encounters.
  type Listing = Issue[] | "denied" | "unavailable" | null;
  // The four lists of UI8.12, each with the words of its form (UI8.18).
  const KINDS = [
    { key: "medical_problem", heading: "Medical Problems", fresh: "New Medical Problem", add: "Add medical problem", saved: "The medical problem was saved.", denied: "You do not have permission to add medical problems." },
    { key: "medication", heading: "Medications", fresh: "New Medication", add: "Add medication", saved: "The medication was saved.", denied: "You do not have permission to add medications." },
    { key: "surgery", heading: "Surgeries", fresh: "New Surgery", add: "Add surgery", saved: "The surgery was saved.", denied: "You do not have permission to add surgeries." },
    { key: "dental_issue", heading: "Dental Issues", fresh: "New Dental Issue", add: "Add dental issue", saved: "The dental issue was saved.", denied: "You do not have permission to add dental issues." },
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

  async function record(key: Key, denied: string) {
    if (!patient) {
      return;
    }
    recording[key] = true;
    recorded[key] = false;
    refusals[key] = [];
    const sent =
      key === "medical_problem" ? await addProblem(patient.uuid, drafts[key]) : await addIssue(patient.pid, key, drafts[key]);
    recording[key] = false;
    if (sent.kind === "done") {
      drafts[key] = blankProblem();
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
          <li>{issue.title ?? ""}{period(issue) ? ` (${period(issue)})` : ""}</li>
        {/each}
      </ul>
    {/if}
    <h3>{i18n.xl(kind.fresh)}</h3>
    <Form label={i18n.xl(kind.fresh)} onsubmit={() => record(kind.key, kind.denied)}>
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
      <Button type="submit" disabled={recording[kind.key]}>{i18n.xl(kind.add)}</Button>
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
