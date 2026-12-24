<script lang="ts">
  // What an application asks the signed-in user to allow (AC4.107). The form
  // is posted by the browser itself, so that the answer's redirect back to the
  // application is followed.
  import { Button, CheckboxInput, Fieldset, Form, HiddenInput } from "@lilydesignsystem/svelte-headless";
  import { onMount } from "svelte";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { CONSENT_ACTION, loadConsent, post, type Consent, type Loaded } from "#lib/oauth.ts";

  let result: Loaded<Consent> | null = $state(null);

  onMount(async () => {
    result = await loadConsent();
  });
</script>

<svelte:head>
  <title>{i18n.xl("Authorize")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Authorize")}</h1>
{#if result?.kind === "nothing"}
  <p role="alert">{i18n.xl("No application is waiting for your permission. Start again from the application.")}</p>
{:else if result?.kind === "unreachable"}
  <p role="alert">{i18n.xl("The service cannot be reached. Try again shortly.")}</p>
{:else if result?.kind === "shown"}
  {const consent = $derived(result.shown)}
  <p><strong>{consent.client_name}</strong> {i18n.xl("is requesting access to your account")}</p>
  <p>{i18n.xl("Signed in as")} {consent.username}</p>
  <Form label={i18n.xl("Authorize")} method="post" action={CONSENT_ACTION} onsubmit={post}>
    <HiddenInput name="csrf_token_form" value={consent.csrf_token} />
    {#each consent.carried as scope (scope)}
      <HiddenInput name={`scope[${scope}]`} value={scope} />
    {/each}
    {#each consent.cards as card (card.key)}
      <Fieldset legend={`${card.name} (${card.context})`}>
        <p>{card.description.map((text) => i18n.xl(text)).join(". ")}</p>
        {#each card.actions as action (action.value)}
          <label>
            <CheckboxInput name={`grant[${card.key}][actions][]`} value={action.value} label={i18n.xl(action.label)} checked />
            {i18n.xl(action.label)}
          </label>
        {/each}
        {#each card.categories as category (category.value)}
          <label>
            <CheckboxInput
              name={`grant[${card.key}][categories][]`}
              value={category.value}
              label={i18n.xl(category.label)}
              checked={category.selected}
            />
            {i18n.xl(category.label)}
          </label>
        {/each}
      </Fieldset>
    {/each}
    {#each consent.scopes as scope (scope.value)}
      <p>
        <label>
          <CheckboxInput name={`scope[${scope.value}]`} value={scope.value} label={i18n.xl(scope.label)} checked />
          {i18n.xl(scope.label)}
        </label>
      </p>
    {/each}
    {#if consent.offline_until !== null}
      {const offline = $derived(`${i18n.xl("Offline access until")} ${consent.offline_until}`)}
      <p><label><CheckboxInput name="scope[offline_access]" value="offline_access" label={offline} checked /> {offline}</label></p>
    {/if}
    <Button type="submit" name="proceed" value="1">{i18n.xl("Authorize")}</Button>
    <Button type="submit" name="deny" value="1">{i18n.xl("Deny")}</Button>
  </Form>
{/if}
