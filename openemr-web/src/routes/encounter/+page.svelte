<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import type { Reply } from "#lib/api.ts";
  import { Button, ErrorMessage, Field, Form, TextAreaInput, TextInput } from "@lilydesignsystem/svelte-headless";
  import { addSoapNote, addVitals, ENTERED, shown, updateSoapNote, soapNotes, vitals, type SoapNote, type Vitals } from "#lib/notes.ts";
  import { UUID } from "#lib/patient.ts";

  let patient = $state("");
  let notes: SoapNote[] | "denied" | "unavailable" | null = $state(null);
  let taken: Vitals[] | "denied" | "unavailable" | null = $state(null);
  let message = $state("");
  let draft = $state({ subjective: "", objective: "", assessment: "", plan: "" });
  let problems: string[] = $state([]);
  let saved = $state(false);
  // The note being changed, when one is (UI8.17).
  let changing: number | null = $state(null);
  let saving = $state(false);
  let identity = { pid: "", eid: "" };
  const blankVitals = () => ({ bps: "", bpd: "", pulse: "", respiration: "", temperature: "", oxygen_saturation: "", weight: "", height: "", note: "" });
  let reading = $state(blankVitals());
  let readingProblems: string[] = $state([]);
  let readingSaved = $state(false);
  let recording = $state(false);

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
    identity = { pid, eid };
    if (!UUID.test(patient) || !/^[0-9]+$/.test(pid) || !/^[0-9]+$/.test(eid)) {
      message = "No encounter was chosen.";
      return;
    }
    await load();
  });

  async function load() {
    const { pid, eid } = identity;
    const [soap, vital] = await Promise.all([soapNotes(pid, eid), vitals(pid, eid)]);
    const [a, b] = [outcome(soap), outcome(vital)];
    if (a === "signed-out" || b === "signed-out") {
      await goto("/login");
      return;
    }
    notes = a;
    taken = b;
  }

  async function record() {
    recording = true;
    readingSaved = false;
    readingProblems = [];
    const sent = await addVitals(identity.pid, identity.eid, reading);
    recording = false;
    if (sent.kind === "done") {
      reading = blankVitals();
      readingSaved = true;
      await load();
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      readingProblems = ["You do not have permission to write vitals."];
    } else if (sent.kind === "refused") {
      readingProblems = sent.messages;
    } else {
      readingProblems = ["The service cannot be reached. Try again shortly."];
    }
  }

  function change(note: SoapNote) {
    changing = note.id;
    saved = false;
    problems = [];
    draft = {
      subjective: note.subjective ?? "",
      objective: note.objective ?? "",
      assessment: note.assessment ?? "",
      plan: note.plan ?? "",
    };
  }

  function cancel() {
    changing = null;
    draft = { subjective: "", objective: "", assessment: "", plan: "" };
    problems = [];
  }

  async function save() {
    saving = true;
    saved = false;
    problems = [];
    const sent =
      changing === null
        ? await addSoapNote(identity.pid, identity.eid, draft)
        : await updateSoapNote(identity.pid, identity.eid, changing, draft);
    saving = false;
    if (sent.kind === "done") {
      draft = { subjective: "", objective: "", assessment: "", plan: "" };
      changing = null;
      saved = true;
      await load();
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else if (sent.kind === "forbidden") {
      problems = ["You do not have permission to write notes."];
    } else if (sent.kind === "refused") {
      problems = sent.messages;
    } else {
      problems = ["The service cannot be reached. Try again shortly."];
    }
  }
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

  <h2>{i18n.xl("New Vitals")}</h2>
  <Form label={i18n.xl("New Vitals")} onsubmit={record}>
    {#each ENTERED as [name, label] (name)}
      <Field label={i18n.xl(label)} inputId={`new-${name}`}>
        <TextInput id={`new-${name}`} label={i18n.xl(label)} inputmode="decimal" autocomplete="off" bind:value={reading[name]} />
      </Field>
    {/each}
    <Field label={i18n.xl("Note")} inputId="new-vitals-note">
      <TextInput id="new-vitals-note" label={i18n.xl("Note")} autocomplete="off" bind:value={reading.note} />
    </Field>
    {#each readingProblems as problem (problem)}
      <ErrorMessage role="alert">{i18n.xl(problem)}</ErrorMessage>
    {/each}
    {#if readingSaved}
      <p role="status">{i18n.xl("The vitals were saved.")}</p>
    {/if}
    <Button type="submit" disabled={recording}>{i18n.xl("Save vitals")}</Button>
  </Form>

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
        <Button type="button" onclick={() => change(note)}>{i18n.xl("Edit note")}</Button>
      </section>
    {/each}
  {/if}

  <h2>{changing === null ? i18n.xl("New SOAP Note") : i18n.xl("Edit SOAP Note")}</h2>
  <Form label={changing === null ? i18n.xl("New SOAP Note") : i18n.xl("Edit SOAP Note")} onsubmit={save}>
    <Field label={i18n.xl("Subjective")} inputId="new-subjective">
      <TextAreaInput id="new-subjective" label={i18n.xl("Subjective")} rows={3} bind:value={draft.subjective} />
    </Field>
    <Field label={i18n.xl("Objective")} inputId="new-objective">
      <TextAreaInput id="new-objective" label={i18n.xl("Objective")} rows={3} bind:value={draft.objective} />
    </Field>
    <Field label={i18n.xl("Assessment")} inputId="new-assessment">
      <TextAreaInput id="new-assessment" label={i18n.xl("Assessment")} rows={3} bind:value={draft.assessment} />
    </Field>
    <Field label={i18n.xl("Plan")} inputId="new-plan">
      <TextAreaInput id="new-plan" label={i18n.xl("Plan")} rows={3} bind:value={draft.plan} />
    </Field>
    {#each problems as problem (problem)}
      <ErrorMessage role="alert">{i18n.xl(problem)}</ErrorMessage>
    {/each}
    {#if saved}
      <p role="status">{i18n.xl("The note was saved.")}</p>
    {/if}
    <Button type="submit" disabled={saving}>{i18n.xl("Save")}</Button>
    {#if changing !== null}
      <Button type="button" onclick={cancel}>{i18n.xl("Cancel")}</Button>
    {/if}
  </Form>
{/if}
