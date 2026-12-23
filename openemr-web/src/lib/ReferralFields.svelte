<!--
  A referral's fields (UI8.31, UI8.36), shared by the form that adds one and
  the form that changes one. `prefix` keeps the two forms' ids apart.
-->
<script lang="ts">
  import { DateInput, Field, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { RISK_LEVELS, type ReferralDraft } from "#lib/transactions.ts";

  let { draft = $bindable(), prefix, npiRequired = true }: { draft: ReferralDraft; prefix: string; npiRequired?: boolean } = $props();
</script>

<Field label={i18n.xl("Referral Date")} inputId={`${prefix}-date`} required>
  <DateInput id={`${prefix}-date`} label={i18n.xl("Referral Date")} required bind:value={draft.referralDate} />
</Field>
<Field label={i18n.xl("Reason")} inputId={`${prefix}-body`} required>
  <TextInput id={`${prefix}-body`} label={i18n.xl("Reason")} autocomplete="off" required bind:value={draft.body} />
</Field>
<Field label={i18n.xl("Referred By (NPI)")} inputId={`${prefix}-by`} required={npiRequired}>
  <TextInput id={`${prefix}-by`} label={i18n.xl("Referred By (NPI)")} autocomplete="off" inputmode="numeric" required={npiRequired} bind:value={draft.referByNpi} />
</Field>
<Field label={i18n.xl("Referred To (NPI)")} inputId={`${prefix}-to`}>
  <TextInput id={`${prefix}-to`} label={i18n.xl("Referred To (NPI)")} autocomplete="off" inputmode="numeric" bind:value={draft.referToNpi} />
</Field>
<Field label={i18n.xl("Diagnosis")} inputId={`${prefix}-diag`}>
  <TextInput id={`${prefix}-diag`} label={i18n.xl("Diagnosis")} autocomplete="off" bind:value={draft.referDiagnosis} />
</Field>
<Field label={i18n.xl("Risk Level")} inputId={`${prefix}-risk`} required>
  <Select id={`${prefix}-risk`} label={i18n.xl("Risk Level")} required bind:value={draft.riskLevel}>
    {#each RISK_LEVELS as [value, title] (value)}
      <option {value}>{i18n.xl(title)}</option>
    {/each}
  </Select>
</Field>
