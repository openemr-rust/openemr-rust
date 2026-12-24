<!--
  Adding a transaction of another type (UI8.39): a patient or physician
  request, a legal or a billing note, AP6.116 with its type and details.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { Button, ErrorMessage, Field, Form, Select, TextAreaInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { signedIn } from "#lib/auth.ts";
  import { hold } from "#lib/unsaved.ts";
  import { addOther, OTHER_TYPES } from "#lib/transactions.ts";

  let { pid, onsaved }: { pid: number; onsaved: () => Promise<void> } = $props();

  let type: string = $state(OTHER_TYPES[0][0]);
  let details = $state("");
  onMount(() => hold("other-transaction", () => details.trim() !== ""));
  let refusals: string[] = $state([]);
  let saved = $state(false);
  let busy = $state(false);

  async function save() {
    busy = true;
    saved = false;
    refusals = [];
    // The user's own group, as OpenEMR's form files it (`authProvider`).
    const who = await signedIn();
    const sent = who.kind === "signed" ? await addOther(pid, type, details, who.signed.group) : who;
    busy = false;
    if (sent.kind === "done") {
      details = "";
      saved = true;
      await onsaved();
    } else {
      refusals = refusalOf(sent, "You do not have permission to add transactions.");
    }
  }
</script>

<h3>{i18n.xl("New Transaction")}</h3>
<Form label={i18n.xl("New Transaction")} onsubmit={save}>
  <Field label={i18n.xl("Type")} inputId="tx-type" required>
    <Select id="tx-type" label={i18n.xl("Type")} required bind:value={type}>
      {#each OTHER_TYPES as [value, title] (value)}
        <option {value}>{i18n.xl(title)}</option>
      {/each}
    </Select>
  </Field>
  <Field label={i18n.xl("Details")} inputId="tx-details" required>
    <TextAreaInput id="tx-details" label={i18n.xl("Details")} rows={3} required bind:value={details} />
  </Field>
  {#each refusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  {#if saved}
    <p role="status">{i18n.xl("The transaction was saved.")}</p>
  {/if}
  <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Add transaction")}</Button>
</Form>
