<!--
  Opening an encounter for a patient (UI8.28): its visit category (AP6.131),
  class (AP6.28), date and reason, sent as AP6.53; then the encounter's page.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { Button, DateInput, ErrorMessage, Field, Form, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf, shown, type Shown } from "#lib/api.ts";
  import { addEncounter, blankEncounter, createdNumber, listClasses, listVisitCategories, type EncounterClass, type VisitCategory } from "#lib/encounters.ts";
  import { encounterPage } from "#lib/notes.ts";
  import { differs, hold } from "#lib/unsaved.ts";

  let { patient }: { patient: { uuid: string; pid: number } } = $props();

  let categories: Shown<VisitCategory> = $state(null);
  let classes: EncounterClass[] = $state([]);
  let draft = $state(blankEncounter());
  let refusals: string[] = $state([]);
  let busy = $state(false);
  // Typed text is not left without asking (UI8.46).
  onMount(() => hold("new-encounter", () => differs(draft, blankEncounter())));

  onMount(async () => {
    const [offered, kinds] = await Promise.all([listVisitCategories(), listClasses()]);
    categories = shown(offered);
    classes = kinds.kind === "done" ? kinds.value : [];
  });

  async function open() {
    busy = true;
    refusals = [];
    const sent = await addEncounter(patient.uuid, draft);
    busy = false;
    const number = createdNumber(sent);
    if (number !== null) {
      draft = blankEncounter();
      await goto(encounterPage(patient.uuid, patient.pid, number));
    } else {
      refusals = refusalOf(sent, "You do not have permission to open encounters.");
    }
  }
</script>

<h3>{i18n.xl("New Encounter")}</h3>
{#if categories === "denied"}
  <p>{i18n.xl("You do not have permission to open encounters.")}</p>
{:else if categories === "unavailable"}
  <p role="alert">{i18n.xl("The visit categories could not be read.")}</p>
{:else if categories}
  <Form label={i18n.xl("New Encounter")} onsubmit={open}>
    <Field label={i18n.xl("Visit Category")} inputId="ne-category" required>
      <Select id="ne-category" label={i18n.xl("Visit Category")} required bind:value={draft.pc_catid}>
        <option value="">{i18n.xl("Choose…")}</option>
        {#each categories as category (category.pc_catid)}
          <option value={String(category.pc_catid)}>{i18n.xl(category.pc_catname)}</option>
        {/each}
      </Select>
    </Field>
    {#if classes.length > 0}
      <Field label={i18n.xl("Class")} inputId="ne-class" required>
        <Select id="ne-class" label={i18n.xl("Class")} required bind:value={draft.class_code}>
          {#each classes as kind (kind.option_id)}
            <option value={kind.option_id}>{i18n.xl(kind.title)}</option>
          {/each}
        </Select>
      </Field>
    {/if}
    <Field label={i18n.xl("Date of Service")} inputId="ne-date">
      <DateInput id="ne-date" label={i18n.xl("Date of Service")} bind:value={draft.date} />
    </Field>
    <Field label={i18n.xl("Reason")} inputId="ne-reason">
      <TextInput id="ne-reason" label={i18n.xl("Reason")} autocomplete="off" bind:value={draft.reason} />
    </Field>
    {#each refusals as refusal (refusal)}
      <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
    {/each}
    <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Open encounter")}</Button>
  </Form>
{/if}
