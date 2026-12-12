<!--
  Changing a referral (UI8.36): AP6.117's PUT. The route changes only a
  field the referral already has, and ignores an empty value, so the form
  says which fields written did not take.
-->
<script lang="ts">
  import { untrack } from "svelte";
  import { goto } from "$app/navigation";
  import { Button, ErrorMessage, Form } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { changeReferral, notChanged, referralDraftOf, type Transaction } from "#lib/transactions.ts";
  import ReferralFields from "#lib/ReferralFields.svelte";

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
  let draft = $state(untrack(() => referralDraftOf(transaction)));
  let refusals: string[] = $state([]);
  let untaken: string[] = $state([]);
  let busy = $state(false);

  async function save() {
    busy = true;
    refusals = [];
    untaken = [];
    const sent = await changeReferral(transaction.form_id ?? 0, draft);
    if (sent.kind === "done") {
      untaken = notChanged(draft, await onsaved());
      busy = false;
      if (untaken.length === 0) {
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
  <Button type="submit" disabled={busy}>{i18n.xl("Save referral")}</Button>
  <Button type="button" onclick={oncancel}>{i18n.xl("Cancel")}</Button>
</Form>
