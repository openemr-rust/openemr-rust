<!--
  The encounter's own details, and changing its reason (UI8.34): read from
  the patient's encounters (AP6.51), changed with AP6.55.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { Button, ErrorMessage, Field, Form, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { session } from "#lib/auth.ts";
  import { dayOf, findEncounter, updateReason, type Editor, type Encounter } from "#lib/encounters.ts";

  let { patient, eid }: { patient: string; eid: string } = $props();

  // Not read yet (`undefined`), none of that number (`null`), or why it cannot be shown.
  let encounter: Encounter | null | "denied" | "unavailable" | undefined = $state(undefined);
  let editor: Editor | null = $state(null);
  let changing = $state(false);
  let reason = $state("");
  let refusals: string[] = $state([]);
  let saved = $state(false);
  let busy = $state(false);

  async function load() {
    const reply = await findEncounter(patient, eid);
    if (reply.kind === "signed-out") {
      await goto("/login");
    } else {
      encounter = reply.kind === "done" ? reply.value : reply.kind === "forbidden" ? "denied" : "unavailable";
    }
  }

  onMount(async () => {
    const [, signed] = await Promise.all([load(), session()]);
    editor = signed ? { username: signed.username, group: signed.group } : null;
  });

  function change(current: Encounter) {
    reason = current.reason ?? "";
    changing = true;
    saved = false;
    refusals = [];
  }

  async function save(current: Encounter) {
    if (!editor) {
      return;
    }
    busy = true;
    refusals = [];
    const sent = await updateReason(patient, current.euuid, reason, editor);
    busy = false;
    if (sent.kind === "done") {
      changing = false;
      saved = true;
      await load();
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else {
      refusals = refusalOf(sent, "You do not have permission to change encounters.");
    }
  }
</script>

<h2>{i18n.xl("Details")}</h2>
{#if encounter === "denied"}
  <p>{i18n.xl("You do not have permission to view encounters.")}</p>
{:else if encounter === "unavailable"}
  <p role="alert">{i18n.xl("The encounter could not be read.")}</p>
{:else if encounter}
  {@const current = encounter}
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
  {#if saved}
    <p role="status">{i18n.xl("The encounter was saved.")}</p>
  {/if}
  {#if changing}
    <Form label={i18n.xl("Change Reason")} onsubmit={() => save(current)}>
      <Field label={i18n.xl("Reason")} inputId="enc-reason">
        <TextInput id="enc-reason" label={i18n.xl("Reason")} autocomplete="off" bind:value={reason} />
      </Field>
      {#each refusals as refusal (refusal)}
        <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
      {/each}
      <Button type="submit" disabled={busy || !editor}>{i18n.xl("Save reason")}</Button>
      <Button type="button" onclick={() => (changing = false)}>{i18n.xl("Cancel")}</Button>
    </Form>
  {:else}
    <Button type="button" onclick={() => change(current)}>{i18n.xl("Change reason")}</Button>
  {/if}
{:else if encounter === null}
  <p>{i18n.xl("No such encounter.")}</p>
{/if}
