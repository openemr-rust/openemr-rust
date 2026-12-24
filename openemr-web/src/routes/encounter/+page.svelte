<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf, type Reply, type Shown } from "#lib/api.ts";
  import Listing from "#lib/Listing.svelte";
  import { Button, ErrorMessage, Field, Form, TextAreaInput, TextInput } from "@lilydesignsystem/svelte-headless";
  import { addSoapNote, addVitals, ENTERED, shown, updateSoapNote, soapNotes, vitals, type SoapNote, type Vitals } from "#lib/notes.ts";
  import { UUID } from "#lib/patient.ts";
  import { differs, hold, mayReplace } from "#lib/unsaved.ts";
  import { focusOn } from "#lib/focus.ts";
  import EncounterDetails from "#lib/EncounterDetails.svelte";

  let patient = $state("");
  let notes: Shown<SoapNote> = $state(null);
  let taken: Shown<Vitals> = $state(null);
  let message = $state("");
  const blankNote = () => ({ subjective: "", objective: "", assessment: "", plan: "" });
  let draft = $state(blankNote());
  // What the note's form started with, to know what is typed and not saved (UI8.46).
  let start = blankNote();
  let problems: string[] = $state([]);
  let saved = $state(false);
  // The note being changed, when one is (UI8.17).
  let changing: number | null = $state(null);
  let saving = $state(false);
  let identity = $state({ pid: "", eid: "" });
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

  onMount(() => {
    const release = [hold("note", () => differs(draft, start)), hold("vitals", () => differs(reading, blankVitals()))];
    return () => release.forEach((free) => free());
  });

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
    // Each list is shown as soon as it comes (UI8.5).
    const [a, b] = await Promise.all([
      soapNotes(pid, eid).then((reply) => {
        const got = outcome(reply);
        notes = got === "signed-out" ? notes : got;
        return got;
      }),
      vitals(pid, eid).then((reply) => {
        const got = outcome(reply);
        taken = got === "signed-out" ? taken : got;
        return got;
      }),
    ]);
    if (a === "signed-out" || b === "signed-out") {
      await goto("/login");
    }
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
    } else {
      readingProblems = refusalOf(sent, "You do not have permission to write vitals.");
    }
  }

  // The button that opened a note, to go back to on Cancel (UI8.3).
  let opener: EventTarget | null = null;

  function change(note: SoapNote, from: EventTarget | null) {
    if (!mayReplace("note", (question) => confirm(i18n.xl(question)))) {
      return;
    }
    changing = note.id;
    saved = false;
    problems = [];
    draft = {
      subjective: note.subjective ?? "",
      objective: note.objective ?? "",
      assessment: note.assessment ?? "",
      plan: note.plan ?? "",
    };
    start = { ...draft };
    opener = from;
    void focusOn("new-subjective");
  }

  /** Empty the note's form, for a new note. */
  function clear() {
    changing = null;
    draft = blankNote();
    start = blankNote();
  }

  function cancel() {
    clear();
    problems = [];
    void focusOn(opener as HTMLElement | null);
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
      clear();
      saved = true;
      await load();
    } else {
      problems = refusalOf(sent, "You do not have permission to write notes.");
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
  {#if identity.eid}
    <EncounterDetails {patient} eid={identity.eid} />
  {/if}
  <Listing heading={i18n.xl("Vitals")} list={taken} denied="You do not have permission to view vitals." failed="The vitals could not be read." empty="No vitals recorded">
    {#snippet rows(taken)}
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
    {/snippet}
  </Listing>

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
    <Button type="submit" disabled={recording} disabledFocusable>{i18n.xl("Save vitals")}</Button>
  </Form>

  <Listing heading={i18n.xl("SOAP Note")} list={notes} denied="You do not have permission to view notes." failed="The notes could not be read." empty="No notes recorded">
    {#snippet rows(notes)}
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
          <Button type="button" onclick={(event) => change(note, event.currentTarget)}>{i18n.xl("Edit note")}</Button>
        </section>
      {/each}
    {/snippet}
  </Listing>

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
    <Button type="submit" disabled={saving} disabledFocusable>{i18n.xl("Save")}</Button>
    {#if changing !== null}
      <Button type="button" onclick={cancel}>{i18n.xl("Cancel")}</Button>
    {/if}
  </Form>
{/if}
