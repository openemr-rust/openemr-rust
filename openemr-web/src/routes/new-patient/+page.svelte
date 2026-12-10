<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button, DateInput, ErrorMessage, Field, Form, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import {
    addPatient,
    createdUuid,
    formOf,
    patientPage,
    readPatient,
    SEXES,
    updatePatient,
    UUID,
    type NewPatient,
  } from "#lib/patient.ts";

  let patient: NewPatient = $state({ fname: "", lname: "", sex: "", DOB: "", email: "", phone_home: "", street: "", city: "", state: "", postal_code: "" });
  let problems: string[] = $state([]);
  let busy = $state(false);
  // The patient being changed, when the address names one (UI8.16).
  let editing = $state("");

  onMount(async () => {
    const id = page.url.searchParams.get("id") ?? "";
    if (!UUID.test(id)) {
      return;
    }
    const reply = await readPatient(id);
    if (reply.kind === "done") {
      editing = id;
      patient = formOf(reply.value);
    } else if (reply.kind === "signed-out") {
      await goto("/login");
    } else {
      problems = ["No such patient."];
    }
  });

  async function save() {
    busy = true;
    problems = [];
    const sent = editing ? await updatePatient(editing, patient) : await addPatient(patient);
    busy = false;
    const uuid = editing && sent.kind === "done" ? editing : createdUuid(sent);
    if (uuid) {
      await goto(patientPage(uuid));
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      problems = ["You do not have permission to change patients."];
    } else if (sent.kind === "refused") {
      problems = sent.messages;
    } else {
      problems = ["The service cannot be reached. Try again shortly."];
    }
  }

  const fields: [keyof NewPatient, string][] = [
    ["fname", "First Name"],
    ["lname", "Last Name"],
    ["email", "Email"],
    ["phone_home", "Home Phone"],
    ["street", "Street"],
    ["city", "City"],
    ["state", "State"],
    ["postal_code", "Postal Code"],
  ];
  const heading = $derived(editing ? i18n.xl("Edit Patient") : i18n.xl("New Patient"));
</script>

<svelte:head>
  <title>{heading} · OpenEMR Rust</title>
</svelte:head>

<h1>{heading}</h1>
<Form label={heading} onsubmit={save}>
  {#each fields.slice(0, 2) as [name, label] (name)}
    <Field label={i18n.xl(label)} inputId={`np-${name}`} required>
      <TextInput id={`np-${name}`} label={i18n.xl(label)} autocomplete="off" required bind:value={patient[name]} />
    </Field>
  {/each}
  <Field label={i18n.xl("Sex")} inputId="np-sex" required>
    <Select id="np-sex" label={i18n.xl("Sex")} required bind:value={patient.sex}>
      <option value="">{i18n.xl("Choose…")}</option>
      {#each SEXES as sex (sex)}
        <option value={sex}>{i18n.xl(sex)}</option>
      {/each}
    </Select>
  </Field>
  <Field label={i18n.xl("Date of Birth")} inputId="np-dob" required>
    <DateInput id="np-dob" label={i18n.xl("Date of Birth")} required bind:value={patient.DOB} />
  </Field>
  {#each fields.slice(2) as [name, label] (name)}
    <Field label={i18n.xl(label)} inputId={`np-${name}`}>
      <TextInput id={`np-${name}`} label={i18n.xl(label)} autocomplete="off" bind:value={patient[name]} />
    </Field>
  {/each}
  {#each problems as problem (problem)}
    <ErrorMessage role="alert">{i18n.xl(problem)}</ErrorMessage>
  {/each}
  <Button type="submit" disabled={busy}>{editing ? i18n.xl("Save") : i18n.xl("Add Patient")}</Button>
</Form>
