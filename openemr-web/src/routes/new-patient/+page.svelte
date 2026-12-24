<!--
  Entering a patient (UI8.15), and changing one when the address names one
  (UI8.16). Both are this one page, so the address is followed: the form
  shown is always the one its id asks for.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button, DateInput, ErrorMessage, Field, Form, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { differs, hold } from "#lib/unsaved.ts";
  import {
    addPatient,
    blankPatient,
    createdUuid,
    formOf,
    patientPage,
    readPatient,
    SEXES,
    unreadOf,
    updatePatient,
    UUID,
    type NewPatient,
  } from "#lib/patient.ts";

  // The patient the address names, `null` when it names none.
  const id = $derived(page.url.searchParams.get("id"));
  // The form shown: a new patient's (`editing` null) or that of the patient it
  // was loaded from; none while one is read or when it could not be.
  let form: { editing: string | null } | null = $state(null);
  let unread = $state("");
  let patient: NewPatient = $state(blankPatient());
  // What the form started with, to know what is typed and not saved (UI8.46).
  let start = blankPatient();
  let problems: string[] = $state([]);
  let busy = $state(false);

  onMount(() => hold("patient", () => form !== null && differs(patient, start)));

  function open(editing: string | null, filled: NewPatient) {
    start = { ...filled };
    patient = filled;
    form = { editing };
  }

  $effect(() => {
    const asked = id;
    form = null;
    unread = "";
    problems = [];
    busy = false;
    if (asked === null) {
      open(null, blankPatient());
      return;
    }
    if (!UUID.test(asked)) {
      unread = "No patient was chosen.";
      return;
    }
    void readPatient(asked).then(async (reply) => {
      // An answer that comes after the address has moved on is not shown.
      if (asked !== id) {
        return;
      }
      if (reply.kind === "done") {
        open(asked, formOf(reply.value));
      } else if (reply.kind === "signed-out") {
        await goto("/login");
      } else {
        unread = unreadOf(reply);
      }
    });
  });

  async function save() {
    if (!form) {
      return;
    }
    const [asked, { editing }] = [id, form];
    busy = true;
    problems = [];
    const sent = editing === null ? await addPatient(patient) : await updatePatient(editing, patient);
    // The form has been left for another, which this answer is not about.
    if (asked !== id) {
      return;
    }
    busy = false;
    const uuid = editing !== null && sent.kind === "done" ? editing : createdUuid(sent);
    if (uuid) {
      start = { ...patient };
      await goto(patientPage(uuid));
    } else {
      problems = refusalOf(sent, "You do not have permission to change patients.");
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
  const heading = $derived(id !== null ? i18n.xl("Edit Patient") : i18n.xl("New Patient"));
</script>

<svelte:head>
  <title>{heading} · OpenEMR Rust</title>
</svelte:head>

<h1>{heading}</h1>
{#if unread}
  <p role="alert">{i18n.xl(unread)}</p>
{:else if form}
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
    <Button type="submit" disabled={busy} disabledFocusable>{form.editing !== null ? i18n.xl("Save") : i18n.xl("Add Patient")}</Button>
  </Form>
{:else}
  <p role="status">{i18n.xl("Loading…")}</p>
{/if}
