<script lang="ts">
  import { goto } from "$app/navigation";
  import { Button, DateInput, ErrorMessage, Field, Form, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { addPatient, createdUuid, patientPage, SEXES, type NewPatient } from "#lib/patient.ts";

  let patient: NewPatient = $state({ fname: "", lname: "", sex: "", DOB: "", email: "", phone_home: "", street: "", city: "", state: "", postal_code: "" });
  let problems: string[] = $state([]);
  let busy = $state(false);

  async function save() {
    busy = true;
    problems = [];
    const sent = await addPatient(patient);
    busy = false;
    const uuid = createdUuid(sent);
    if (uuid) {
      await goto(patientPage(uuid));
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      problems = ["You do not have permission to add patients."];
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
</script>

<svelte:head>
  <title>{i18n.xl("New Patient")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("New Patient")}</h1>
<Form label={i18n.xl("New Patient")} onsubmit={save}>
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
  <Button type="submit" disabled={busy}>{i18n.xl("Add Patient")}</Button>
</Form>
