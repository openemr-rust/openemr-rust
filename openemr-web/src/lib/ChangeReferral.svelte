<!--
  Changing a referral (UI8.36): AP6.117's PUT. The route changes only a
  field the referral already has, and ignores an empty value, so the form
  says which fields written did not take.
-->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { Button, ErrorMessage, Form } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { changeReferral, notChanged, referralDraftOf, UNCHECKED, type Transaction } from "#lib/transactions.ts";
  import { focusOn } from "#lib/focus.ts";
  import { differs, hold } from "#lib/unsaved.ts";
  import ReferralFields from "#lib/ReferralFields.svelte";

  let {
    transaction,
    onsaved,
    oncancel,
  }: {
    transaction: Transaction;
    /** Reads the list again and answers the saved row, if it could be read. */
    onsaved: () => Promise<Transaction | undefined>;
    oncancel: () => void;
  } = $props();

  // The form starts from the row once; the page remounts it for another row.
  let draft = $state(untrack(() => referralDraftOf(transaction)));
  let refusals: string[] = $state([]);
  let untaken: string[] = $state([]);
  // Saved, but the row could not be read again to check it.
  let unchecked = $state(false);
  let busy = $state(false);
  // What the form started with, to know what is typed and not saved (UI8.46).
  let start = untrack(() => referralDraftOf(transaction));
  onMount(() => hold("transaction", () => differs(draft, start)));
  onMount(() => void focusOn(`change-ref-${transaction.form_id}-date`));

  async function save() {
    busy = true;
    refusals = [];
    untaken = [];
    unchecked = false;
    const sent = await changeReferral(transaction.form_id ?? 0, draft);
    if (sent.kind === "done") {
      const left = notChanged(draft, await onsaved());
      busy = false;
      unchecked = left === null;
      untaken = left ?? [];
      // A field not taken is still unsaved text.
      start = untaken.length > 0 ? start : { ...draft };
      if (!unchecked && untaken.length === 0) {
        oncancel();
      }
    } else {
      busy = false;
      refusals = refusalOf(sent, "You do not have permission to change transactions.");
    }
  }
</script>

<h3>{i18n.xl("Change Referral")}</h3>
<p>{i18n.xl("A field left empty keeps its value. Leave the NPIs empty to keep the providers.")}</p>
<Form label={i18n.xl("Change Referral")} onsubmit={save}>
  <ReferralFields bind:draft prefix={`change-ref-${transaction.form_id}`} npiRequired={false} />
  {#each refusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  {#if untaken.length > 0}
    <ErrorMessage role="alert">
      {i18n.xl("Not changed, as this referral has no such field:")}
      {untaken.map((label) => i18n.xl(label)).join(", ")}
    </ErrorMessage>
  {/if}
  {#if unchecked}
    <p role="status">{i18n.xl(UNCHECKED)}</p>
  {/if}
  <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Save referral")}</Button>
  <Button type="button" onclick={oncancel}>{i18n.xl("Cancel")}</Button>
</Form>
