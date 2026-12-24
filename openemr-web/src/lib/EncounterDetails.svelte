<!--
  The encounter's own details, and changing them (UI8.34, UI8.37): read from
  the patient's encounters (AP6.51), changed with AP6.55. The visit
  categories are AP6.131's and the classes AP6.28's, as a new encounter's.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { Button, DateInput, ErrorMessage, Field, Form, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { signedIn } from "#lib/auth.ts";
  import { focusOn, refocus } from "#lib/focus.ts";
  import { differs, hold } from "#lib/unsaved.ts";
  import {
    changeOfEncounter,
    dayOf,
    draftOfEncounter,
    encounterNotChanged,
    findEncounter,
    listClasses,
    listVisitCategories,
    updateEncounter,
    type EncounterClass,
    type Encounter,
    type EncounterDraft,
    type VisitCategory,
  } from "#lib/encounters.ts";

  let { patient, eid }: { patient: string; eid: string } = $props();

  // Not read yet (`undefined`), none of that number (`null`), or why it cannot be shown.
  let encounter: Encounter | null | "denied" | "unavailable" | undefined = $state(undefined);
  let changing = $state(false);
  let before: EncounterDraft = $state({ pc_catid: "", class_code: "", date: "", reason: "" });
  let draft: EncounterDraft = $state({ pc_catid: "", class_code: "", date: "", reason: "" });
  let categories: VisitCategory[] = $state([]);
  let classes: EncounterClass[] = $state([]);
  let refusals: string[] = $state([]);
  let untaken: string[] = $state([]);
  let saved = $state(false);
  let busy = $state(false);

  async function load(): Promise<Encounter | null> {
    const reply = await findEncounter(patient, eid);
    if (reply.kind === "signed-out") {
      await goto("/login");
      return null;
    }
    encounter = reply.kind === "done" ? reply.value : reply.kind === "forbidden" ? "denied" : "unavailable";
    return reply.kind === "done" ? reply.value : null;
  }

  onMount(() => {
    void load();
    // Typed text is not left without asking (UI8.46).
    return hold("encounter", () => changing && differs(draft, before));
  });

  async function change(current: Encounter) {
    before = draftOfEncounter(current);
    draft = draftOfEncounter(current);
    changing = true;
    saved = false;
    refusals = [];
    untaken = [];
    void focusOn("enc-date");
    // Each list is offered when it can be read; without one, that field is not asked.
    const [offered, kinds] = await Promise.all([listVisitCategories(), listClasses()]);
    categories = offered.kind === "done" ? offered.value : [];
    classes = kinds.kind === "done" ? kinds.value : [];
  }

  async function save(current: Encounter) {
    busy = true;
    refusals = [];
    untaken = [];
    const body = changeOfEncounter(before, draft);
    // Who changes it is sent with it (AP6.55).
    const who = await signedIn();
    const sent = who.kind === "signed" ? await updateEncounter(patient, current.euuid, body, who.signed) : who;
    if (sent.kind === "done") {
      untaken = encounterNotChanged(body, await load());
      busy = false;
      changing = untaken.length > 0;
      saved = true;
      await refocus("enc-change");
    } else {
      busy = false;
      refusals = refusalOf(sent, "You do not have permission to change encounters.");
    }
  }

  // The encounter's own category stays choosable when the list leaves it out.
  const choosable = (current: Encounter): { id: string; name: string }[] => {
    const offered = categories.map((c) => ({ id: String(c.pc_catid), name: c.pc_catname }));
    const own = before.pc_catid;
    return own === "" || offered.some((c) => c.id === own) ? offered : [{ id: own, name: current.pc_catname ?? own }, ...offered];
  };
</script>

<h2>{i18n.xl("Details")}</h2>
{#if saved && untaken.length === 0}
  <p role="status">{i18n.xl("The encounter was saved.")}</p>
{/if}
{#if encounter === "denied"}
  <p>{i18n.xl("You do not have permission to view encounters.")}</p>
{:else if encounter === "unavailable"}
  <p role="alert">{i18n.xl("The encounter could not be read.")}</p>
{:else if encounter}
  {const current = $derived(encounter)}
  <dl>
    <dt>{i18n.xl("Date")}</dt>
    <dd>{dayOf(current.date)}</dd>
    <dt>{i18n.xl("Reason")}</dt>
    <dd>{current.reason ?? ""}</dd>
    <dt>{i18n.xl("Category")}</dt>
    <dd>{i18n.xl(current.pc_catname ?? "")}</dd>
    <dt>{i18n.xl("Class")}</dt>
    <dd>{i18n.xl(current.class_title ?? "")}</dd>
    <dt>{i18n.xl("Facility")}</dt>
    <dd>{current.facility_name ?? ""}</dd>
    <dt>{i18n.xl("Provider")}</dt>
    <dd>{current.provider_username ?? ""}</dd>
  </dl>
  {#if changing}
    <Form label={i18n.xl("Change Encounter")} onsubmit={() => save(current)}>
      <Field label={i18n.xl("Date of Service")} inputId="enc-date">
        <DateInput id="enc-date" label={i18n.xl("Date of Service")} bind:value={draft.date} />
      </Field>
      {#if categories.length > 0}
        <Field label={i18n.xl("Visit Category")} inputId="enc-category">
          <Select id="enc-category" label={i18n.xl("Visit Category")} bind:value={draft.pc_catid}>
            {#each choosable(current) as category (category.id)}
              <option value={category.id}>{i18n.xl(category.name)}</option>
            {/each}
          </Select>
        </Field>
      {/if}
      {#if classes.length > 0}
        <Field label={i18n.xl("Class")} inputId="enc-class">
          <Select id="enc-class" label={i18n.xl("Class")} bind:value={draft.class_code}>
            {#each classes as kind (kind.option_id)}
              <option value={kind.option_id}>{i18n.xl(kind.title)}</option>
            {/each}
          </Select>
        </Field>
      {/if}
      <Field label={i18n.xl("Reason")} inputId="enc-reason">
        <TextInput id="enc-reason" label={i18n.xl("Reason")} autocomplete="off" bind:value={draft.reason} />
      </Field>
      {#each refusals as refusal (refusal)}
        <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
      {/each}
      {#if untaken.length > 0}
        <ErrorMessage role="alert">
          {i18n.xl("Not changed:")}
          {untaken.map((label) => i18n.xl(label)).join(", ")}.
          {#if untaken.includes("Date of Service")}
            {i18n.xl("Changing the date of service needs permission to change encounter dates.")}
          {/if}
        </ErrorMessage>
      {/if}
      <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Save encounter")}</Button>
      <Button type="button" onclick={() => { changing = false; void focusOn("enc-change"); }}>{i18n.xl("Cancel")}</Button>
    </Form>
  {:else}
    <Button type="button" id="enc-change" onclick={() => change(current)}>{i18n.xl("Change encounter")}</Button>
  {/if}
{:else if encounter === null}
  <p>{i18n.xl("No such encounter.")}</p>
{/if}
