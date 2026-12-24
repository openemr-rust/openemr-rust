<script lang="ts">
  import { goto } from "$app/navigation";
  import { Button, DateInput, ErrorMessage, Field, Form, Table, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { patientPage } from "#lib/patient.ts";
  import { displayName, blankSearch, findPatients, PAGE, type PatientRow, type Search } from "#lib/patients.ts";

  let search: Search = $state(blankSearch());
  let offset = $state(0);
  let rows: PatientRow[] | null = $state(null);
  let more = $state(false);
  let message = $state("");
  let forbidden = $state(false);
  let busy = $state(false);

  async function load(start: number) {
    busy = true;
    message = "";
    const reply = await findPatients(search, start, fetch);
    busy = false;
    if (reply.kind === "done") {
      offset = start;
      more = reply.value.data.length > PAGE;
      rows = reply.value.data.slice(0, PAGE);
    } else if (reply.kind === "signed-out") {
      await goto("/login");
    } else if (reply.kind === "forbidden") {
      forbidden = true;
    } else if (reply.kind === "refused") {
      rows = null;
      message = reply.message;
    } else {
      message = "The service cannot be reached. Try again shortly.";
    }
  }
</script>

<svelte:head>
  <title>{i18n.xl("Patient Finder")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Patient Finder")}</h1>
{#if forbidden}
  <p role="alert">{i18n.xl("You do not have permission to view patients.")}</p>
{:else}
  <Form label={i18n.xl("Search for patients")} onsubmit={() => load(0)}>
    <Field label={i18n.xl("First Name")} inputId="fname">
      <TextInput id="fname" label={i18n.xl("First Name")} autocomplete="off" bind:value={search.fname} />
    </Field>
    <Field label={i18n.xl("Last Name")} inputId="lname">
      <TextInput id="lname" label={i18n.xl("Last Name")} autocomplete="off" bind:value={search.lname} />
    </Field>
    <Field label={i18n.xl("Date of Birth")} inputId="dob">
      <DateInput id="dob" label={i18n.xl("Date of Birth")} bind:value={search.DOB} />
    </Field>
    <Field label={i18n.xl("Home Phone")} inputId="phone">
      <TextInput id="phone" label={i18n.xl("Home Phone")} inputmode="tel" autocomplete="off" bind:value={search.phone_home} />
    </Field>
    <Field label={i18n.xl("Mobile Phone")} inputId="cell">
      <TextInput id="cell" label={i18n.xl("Mobile Phone")} inputmode="tel" autocomplete="off" bind:value={search.phone_cell} />
    </Field>
    <Field label={i18n.xl("Email")} inputId="email">
      <TextInput id="email" label={i18n.xl("Email")} inputmode="email" autocomplete="off" bind:value={search.email} />
    </Field>
    <Field label={i18n.xl("City")} inputId="city">
      <TextInput id="city" label={i18n.xl("City")} autocomplete="off" bind:value={search.city} />
    </Field>
    <Field label={i18n.xl("Postal Code")} inputId="postal">
      <TextInput id="postal" label={i18n.xl("Postal Code")} autocomplete="off" bind:value={search.postal_code} />
    </Field>
    {#if message}
      <ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>
    {/if}
    <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Search")}</Button>
  </Form>

  {#if rows}
    <p role="status">
      {rows.length === 0 ? i18n.xl("No patients found") : `${offset + 1}–${offset + rows.length}`}
    </p>
    {#if rows.length > 0}
      <Table label={i18n.xl("Patients")}>
        <thead>
          <tr>
            <th scope="col">{i18n.xl("Name")}</th>
            <th scope="col">{i18n.xl("ID")}</th>
            <th scope="col">{i18n.xl("Date of Birth")}</th>
            <th scope="col">{i18n.xl("Sex")}</th>
            <th scope="col">{i18n.xl("Home Phone")}</th>
            <th scope="col">{i18n.xl("City")}</th>
          </tr>
        </thead>
        <tbody>
          {#each rows as row (row.uuid)}
            <tr>
              <td><a href={patientPage(row.uuid)}>{displayName(row)}</a></td>
              <td>{row.pubpid}</td>
              <td>{row.DOB ?? ""}</td>
              <td>{row.sex ?? ""}</td>
              <td>{row.phone_home ?? ""}</td>
              <td>{row.city ?? ""}</td>
            </tr>
          {/each}
        </tbody>
      </Table>
    {/if}
    <nav aria-label={i18n.xl("Pages")}>
      <Button type="button" disabled={busy || offset === 0} disabledFocusable onclick={() => load(Math.max(0, offset - PAGE))}>{i18n.xl("Previous")}</Button>
      <Button type="button" disabled={busy || !more} disabledFocusable onclick={() => load(offset + PAGE)}>{i18n.xl("Next")}</Button>
    </nav>
  {/if}
{/if}
