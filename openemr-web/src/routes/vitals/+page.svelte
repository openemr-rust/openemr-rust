<!--
  A patient's vitals over time (UI8.42), as OpenEMR's encounter/trend_form.php
  tabulates them: FHIR vital-signs observations (FH7.60), one row a time.
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Table } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { UUID } from "#lib/patient.ts";
  import { patientPage } from "#lib/patient.ts";
  import { vitalsHistory, whenOf, type History } from "#lib/vitals.ts";

  const id = $derived(page.url.searchParams.get("id") ?? "");
  // Not read yet (`null`), read, or why it cannot be shown.
  let found: History | "denied" | "unavailable" | "no-patient" | null = $state(null);

  $effect(() => {
    const asked = id;
    found = null;
    if (!UUID.test(asked)) {
      found = "no-patient";
      return;
    }
    void vitalsHistory(asked).then(async (reply) => {
      if (reply.kind === "signed-out") {
        await goto("/login");
      } else if (asked === id) {
        found = reply.kind === "done" ? reply.value : reply.kind === "forbidden" ? "denied" : "unavailable";
      }
    });
  });
</script>

<svelte:head>
  <title>{i18n.xl("Vitals")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Vitals")}</h1>
{#if found === "no-patient"}
  <p role="alert">{i18n.xl("No patient was chosen.")}</p>
{:else}
  <p><a href={patientPage(id)}>{i18n.xl("Demographics")}</a></p>
  {#if found === "denied"}
    <p>{i18n.xl("You do not have permission to view vitals.")}</p>
  {:else if found === "unavailable"}
    <p role="alert">{i18n.xl("The vitals could not be read.")}</p>
  {:else if found && found.times.length === 0}
    <p>{i18n.xl("No vitals have been documented.")}</p>
  {:else if found}
    {@const table = found}
    <Table label={i18n.xl("Vitals")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Date")}</th>
          {#each table.names as name (name)}
            <th scope="col">{name}</th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each table.times as time (time.date)}
          <tr>
            <th scope="row">{whenOf(time.date)}</th>
            {#each table.names as name (name)}
              <td>{time.values[name] ?? ""}</td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
{/if}
