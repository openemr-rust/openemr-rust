<!--
  Changing the details of a transaction of another type (UI8.40): AP6.117's
  PUT with `body`, the one field those layouts have.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import { goto } from "$app/navigation";
  import { Button, ErrorMessage, Field, Form, TextAreaInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { changeDetails, typeOf, type Transaction } from "#lib/transactions.ts";

  let {
    transaction,
    onsaved,
    oncancel,
  }: {
    transaction: Transaction;
    /** Reads the list again and answers the saved row. */
    onsaved: () => Promise<Transaction | undefined>;
    oncancel: () => void;
  } = $props();

  // The form starts from the row once; the page remounts it for another row.
  let details = $state(untrack(() => transaction.body ?? ""));
  let refusals: string[] = $state([]);
  let untaken = $state(false);
  let busy = $state(false);
  const id = $derived(`change-tx-${transaction.form_id}`);

  async function save() {
    busy = true;
    refusals = [];
    untaken = false;
    const sent = await changeDetails(transaction.form_id ?? 0, details);
    if (sent.kind === "done") {
      const saved = await onsaved();
      busy = false;
      // AP6.117 changes only a field the transaction already has.
      untaken = (saved?.body ?? "") !== details.trim();
      if (!untaken) {
        oncancel();
      }
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else {
      busy = false;
      refusals = refusalOf(sent, "You do not have permission to change transactions.");
    }
  }
</script>

<h3>{i18n.xl("Change")} {i18n.xl(typeOf(transaction))}</h3>
<Form label={i18n.xl("Change Transaction")} onsubmit={save}>
  <Field label={i18n.xl("Details")} inputId={id} required>
    <TextAreaInput {id} label={i18n.xl("Details")} rows={3} required bind:value={details} />
  </Field>
  {#each refusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  {#if untaken}
    <ErrorMessage role="alert">{i18n.xl("Not changed, as this transaction has no such field:")} {i18n.xl("Details")}</ErrorMessage>
  {/if}
  <Button type="submit" disabled={busy}>{i18n.xl("Save transaction")}</Button>
  <Button type="button" onclick={oncancel}>{i18n.xl("Cancel")}</Button>
</Form>
