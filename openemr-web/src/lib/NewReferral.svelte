<!--
  Adding a referral to a patient's transactions (UI8.31): AP6.116's `LBTref`.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { Button, ErrorMessage, Form } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { signedIn } from "#lib/auth.ts";
  import { differs, hold } from "#lib/unsaved.ts";
  import { today } from "#lib/appointments.ts";
  import { addReferral, blankReferral } from "#lib/transactions.ts";
  import ReferralFields from "#lib/ReferralFields.svelte";

  let { pid, onsaved }: { pid: number; onsaved: () => Promise<void> } = $props();

  let draft = $state(blankReferral(today()));
  // What the form started with, to know what is typed and not saved (UI8.46).
  let start = blankReferral(today());
  onMount(() => hold("referral", () => differs(draft, start)));
  let refusals: string[] = $state([]);
  let saved = $state(false);
  let busy = $state(false);

  async function save() {
    busy = true;
    saved = false;
    refusals = [];
    // The user's own group, as OpenEMR's form files it (`authProvider`).
    const who = await signedIn();
    const sent = who.kind === "signed" ? await addReferral(pid, draft, who.signed.group) : who;
    busy = false;
    if (sent.kind === "done") {
      start = blankReferral(today());
      draft = { ...start };
      saved = true;
      await onsaved();
    } else {
      refusals = refusalOf(sent, "You do not have permission to add transactions.");
    }
  }
</script>

<h3>{i18n.xl("New Referral")}</h3>
<Form label={i18n.xl("New Referral")} onsubmit={save}>
  <ReferralFields bind:draft prefix="ref" />
  {#each refusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  {#if saved}
    <p role="status">{i18n.xl("The referral was saved.")}</p>
  {/if}
  <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Add referral")}</Button>
</Form>
