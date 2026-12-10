<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import type { Reply } from "#lib/api.ts";
  import { shown, soapNotes, vitals, type SoapNote, type Vitals } from "#lib/notes.ts";
  import { UUID } from "#lib/patient.ts";

  let patient = $state("");
  let notes: SoapNote[] | "denied" | "unavailable" | null = $state(null);
  let taken: Vitals[] | "denied" | "unavailable" | null = $state(null);
  let message = $state("");

  function outcome<T>(reply: Reply<T[]>): T[] | "denied" | "unavailable" | "signed-out" {
    if (reply.kind === "done") {
      return reply.value;
    }
    return reply.kind === "forbidden" ? "denied" : reply.kind === "signed-out" ? "signed-out" : "unavailable";
  }

  onMount(async () => {
    const query = page.url.searchParams;
    patient = query.get("patient") ?? "";
    const [pid, eid] = [query.get("pid") ?? "", query.get("eid") ?? ""];
    if (!UUID.test(patient) || !/^[0-9]+$/.test(pid) || !/^[0-9]+$/.test(eid)) {
      message = "No encounter was chosen.";
      return;
    }
    const [soap, vital] = await Promise.all([soapNotes(pid, eid), vitals(pid, eid)]);
    const [a, b] = [outcome(soap), outcome(vital)];
    if (a === "signed-out" || b === "signed-out") {
      await goto("/login");
      return;
    }
    notes = a;
    taken = b;
  });
</script>

<svelte:head>
  <title>{i18n.xl("Encounter")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Encounter")}</h1>
{#if patient}
  <p><a href={`/patient?id=${encodeURIComponent(patient)}`}>{i18n.xl("Demographics")}</a></p>
{/if}
{#if message}
  <p role="alert">{i18n.xl(message)}</p>
{:else}
  <h2>{i18n.xl("Vitals")}</h2>
  {#if taken === "denied"}
    <p>{i18n.xl("You do not have permission to view vitals.")}</p>
  {:else if taken === "unavailable"}
    <p role="alert">{i18n.xl("The vitals could not be read.")}</p>
  {:else if taken && taken.length === 0}
    <p>{i18n.xl("No vitals recorded")}</p>
  {:else if taken}
    {#each taken as record (record.id)}
      <section aria-label={`${i18n.xl("Vitals")} ${record.date ?? ""}`}>
        <h3>{record.date ?? ""}</h3>
        <dl>
          {#each shown(record) as [label, value] (label)}
            <dt>{i18n.xl(label)}</dt>
            <dd>{value}</dd>
          {/each}
          {#if record.note}
            <dt>{i18n.xl("Note")}</dt>
            <dd>{record.note}</dd>
          {/if}
        </dl>
      </section>
    {/each}
  {/if}

  <h2>{i18n.xl("SOAP Note")}</h2>
  {#if notes === "denied"}
    <p>{i18n.xl("You do not have permission to view notes.")}</p>
  {:else if notes === "unavailable"}
    <p role="alert">{i18n.xl("The notes could not be read.")}</p>
  {:else if notes && notes.length === 0}
    <p>{i18n.xl("No notes recorded")}</p>
  {:else if notes}
    {#each notes as note (note.id)}
      <section aria-label={`${i18n.xl("SOAP Note")} ${note.date ?? ""}`}>
        <h3>{note.date ?? ""}</h3>
        <dl>
          <dt>{i18n.xl("Subjective")}</dt>
          <dd>{note.subjective ?? ""}</dd>
          <dt>{i18n.xl("Objective")}</dt>
          <dd>{note.objective ?? ""}</dd>
          <dt>{i18n.xl("Assessment")}</dt>
          <dd>{note.assessment ?? ""}</dd>
          <dt>{i18n.xl("Plan")}</dt>
          <dd>{note.plan ?? ""}</dd>
        </dl>
      </section>
    {/each}
  {/if}
{/if}
