<script lang="ts">
  // Choosing the patient an application will work with (AC4.171). The search
  // is read by script, so that the names stay out of the page's address; the
  // choice is posted by the browser itself, to follow the service's redirect.
  import {
    Button,
    Field,
    Form,
    HiddenInput,
    Table,
    TableBody,
    TableHead,
    TableRow,
    TableTD,
    TableTH,
    TextInput,
  } from "@lilydesignsystem/svelte-headless";
  import { onMount } from "svelte";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { loadPatients, PATIENT_ACTION, post, type Loaded, type Selection } from "#lib/oauth.ts";

  let names = $state({ fname: "", mname: "", lname: "" });
  let result: Loaded<Selection> | null = $state(null);

  async function search() {
    result = await loadPatients(names);
  }

  onMount(search);
</script>

<svelte:head>
  <title>{i18n.xl("Patient Selection")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Patient Selection")}</h1>
{#if result?.kind === "nothing"}
  <p role="alert">{i18n.xl("No application is waiting for a patient. Start again from the application.")}</p>
{:else if result?.kind === "refused"}
  <p role="alert">{i18n.xl("No access to patient data for this user")}</p>
{:else if result?.kind === "unreachable"}
  <p role="alert">{i18n.xl("The service cannot be reached. Try again shortly.")}</p>
{:else if result?.kind === "shown"}
  {const selection = $derived(result.shown)}
  {#if selection.message}
    <p role="alert">{i18n.xl(selection.message)}</p>
  {/if}
  <Form label={i18n.xl("Search")} onsubmit={search}>
    <Field label={i18n.xl("First Name")} inputId="fname">
      <TextInput id="fname" label={i18n.xl("First Name")} bind:value={names.fname} />
    </Field>
    <Field label={i18n.xl("Middle Name")} inputId="mname">
      <TextInput id="mname" label={i18n.xl("Middle Name")} bind:value={names.mname} />
    </Field>
    <Field label={i18n.xl("Last Name")} inputId="lname">
      <TextInput id="lname" label={i18n.xl("Last Name")} bind:value={names.lname} />
    </Field>
    <Button type="submit">{i18n.xl("Search")}</Button>
  </Form>
  {#if selection.patients.length === 0}
    <p role="status">{i18n.xl("No patients to select")}</p>
  {:else}
    {#if selection.more}
      <p role="status">
        {i18n.xl("Too many search results found. Displaying a limited set of patients. Narrow your search results through the filters above.")}
      </p>
    {/if}
    <Table label={i18n.xl("Patient Selection")}>
      <TableHead>
        <TableRow>
          <TableTH>{i18n.xl("Name")}</TableTH>
          <TableTH>{i18n.xl("DOB")}</TableTH>
          <TableTH>{i18n.xl("Sex")}</TableTH>
          <TableTH>{i18n.xl("Email")}</TableTH>
          <TableTH>{i18n.xl("Select patient")}</TableTH>
        </TableRow>
      </TableHead>
      <TableBody>
        {#each selection.patients as patient (patient.uuid)}
          {const name = $derived([patient.fname, patient.mname, patient.lname].filter((part) => part !== "").join(" "))}
          <TableRow>
            <TableTD>{name}</TableTD>
            <TableTD>{patient.dob}</TableTD>
            <TableTD>{patient.sex}</TableTD>
            <TableTD>{patient.email}</TableTD>
            <TableTD>
              <Form label={name} method="post" action={PATIENT_ACTION} onsubmit={post}>
                <HiddenInput name="csrf_token" value={selection.csrf_token} />
                <Button type="submit" name="patient_id" value={patient.uuid} label={`${i18n.xl("Select patient")}: ${name}`}>
                  {i18n.xl("Select patient")}
                </Button>
              </Form>
            </TableTD>
          </TableRow>
        {/each}
      </TableBody>
    </Table>
  {/if}
{/if}
