<!--
  Adding a referral to a patient's transactions (UI8.31): AP6.116's `LBTref`.
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { Button, DateInput, ErrorMessage, Field, Form, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { refusalOf } from "#lib/api.ts";
  import { session } from "#lib/auth.ts";
  import { today } from "#lib/appointments.ts";
  import { addReferral, blankReferral, RISK_LEVELS } from "#lib/transactions.ts";

  let { pid, onsaved }: { pid: number; onsaved: () => Promise<void> } = $props();

  let draft = $state(blankReferral(today()));
  let refusals: string[] = $state([]);
  let saved = $state(false);
  let busy = $state(false);

  async function save() {
    busy = true;
    saved = false;
    refusals = [];
    // The user's own group, as OpenEMR's form files it (`authProvider`).
    const signed = await session();
    if (!signed) {
      busy = false;
      await goto("/login");
      return;
    }
    const sent = await addReferral(pid, draft, signed.group);
    busy = false;
    if (sent.kind === "done") {
      draft = blankReferral(today());
      saved = true;
      await onsaved();
    } else if (sent.kind === "signed-out") {
      await goto("/login");
    } else {
      refusals = refusalOf(sent, "You do not have permission to add transactions.");
    }
  }
</script>

<h3>{i18n.xl("New Referral")}</h3>
<Form label={i18n.xl("New Referral")} onsubmit={save}>
  <Field label={i18n.xl("Referral Date")} inputId="ref-date" required>
    <DateInput id="ref-date" label={i18n.xl("Referral Date")} required bind:value={draft.referralDate} />
  </Field>
  <Field label={i18n.xl("Reason")} inputId="ref-body" required>
    <TextInput id="ref-body" label={i18n.xl("Reason")} autocomplete="off" required bind:value={draft.body} />
  </Field>
  <Field label={i18n.xl("Referred By (NPI)")} inputId="ref-by" required>
    <TextInput id="ref-by" label={i18n.xl("Referred By (NPI)")} autocomplete="off" inputmode="numeric" required bind:value={draft.referByNpi} />
  </Field>
  <Field label={i18n.xl("Referred To (NPI)")} inputId="ref-to">
    <TextInput id="ref-to" label={i18n.xl("Referred To (NPI)")} autocomplete="off" inputmode="numeric" bind:value={draft.referToNpi} />
  </Field>
  <Field label={i18n.xl("Diagnosis")} inputId="ref-diag">
    <TextInput id="ref-diag" label={i18n.xl("Diagnosis")} autocomplete="off" bind:value={draft.referDiagnosis} />
  </Field>
  <Field label={i18n.xl("Risk Level")} inputId="ref-risk" required>
    <Select id="ref-risk" label={i18n.xl("Risk Level")} required bind:value={draft.riskLevel}>
      {#each RISK_LEVELS as [value, title] (value)}
        <option {value}>{i18n.xl(title)}</option>
      {/each}
    </Select>
  </Field>
  {#each refusals as refusal (refusal)}
    <ErrorMessage role="alert">{i18n.xl(refusal)}</ErrorMessage>
  {/each}
  {#if saved}
    <p role="status">{i18n.xl("The referral was saved.")}</p>
  {/if}
  <Button type="submit" disabled={busy}>{i18n.xl("Add referral")}</Button>
</Form>
