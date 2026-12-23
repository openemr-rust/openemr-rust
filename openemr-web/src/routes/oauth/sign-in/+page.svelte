<script lang="ts">
  // The sign-in an application's OAuth 2 request waits on (AC4.100). The form
  // is posted by the browser itself, so that the service's redirects are
  // followed as they are (AC4.106, AC4.184).
  import {
    Button,
    CheckboxInput,
    ErrorMessage,
    Field,
    Fieldset,
    Form,
    HiddenInput,
    PasswordInput,
    RadioInput,
    TextInput,
  } from "@lilydesignsystem/svelte-headless";
  import { onMount } from "svelte";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { loadSignIn, post, SIGN_IN_ACTION, type Loaded, type SignIn } from "#lib/oauth.ts";
  import type { U2fRequest } from "#lib/auth.ts";
  import { askSecurityKey } from "#lib/u2f.ts";

  let result: Loaded<SignIn> | null = $state(null);

  onMount(async () => {
    result = await loadSignIn();
  });

  let unanswered = $state(false);

  // The key's answer goes in the form, which the browser then posts (AC4.103).
  async function useKey(event: SubmitEvent, request: U2fRequest) {
    const form = event.target as HTMLFormElement;
    unanswered = false;
    const assertion = await askSecurityKey(request);
    if (!assertion) {
      unanswered = true;
      return;
    }
    (form.elements.namedItem("mfa_token") as HTMLInputElement).value = JSON.stringify(assertion);
    form.submit();
  }
</script>

<svelte:head>
  <title>{i18n.xl("Sign in")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Sign in")}</h1>
{#if result?.kind === "nothing"}
  <p role="alert">{i18n.xl("No application is waiting for you to sign in. Start again from the application.")}</p>
{:else if result?.kind === "unreachable"}
  <p role="alert">{i18n.xl("The service cannot be reached. Try again shortly.")}</p>
{:else if result?.kind === "shown"}
  {const signIn = $derived(result.shown)}
  <p><strong>{signIn.client_name}</strong> {i18n.xl("is requesting access")}</p>
  {#if signIn.message}
    <ErrorMessage role="alert">{i18n.xl(signIn.message)}</ErrorMessage>
  {/if}
  {#if signIn.step === "code"}
    {#if signIn.u2f}
      {const key = $derived(signIn.u2f)}
      <Form label={i18n.xl("Security key")} method="post" action={SIGN_IN_ACTION} onsubmit={(event: SubmitEvent) => useKey(event, key)}>
        <HiddenInput name="csrf_token_form" value={signIn.csrf_token} />
        <HiddenInput name="user_role" value="api" />
        <HiddenInput name="mfa_type" value="U2F" />
        <HiddenInput name="mfa_token" value="" />
        <p>{i18n.xl("Insert your security key, then press its button when it flashes.")}</p>
        {#if unanswered}
          <ErrorMessage role="alert">{i18n.xl("The security key did not answer. Try again.")}</ErrorMessage>
        {/if}
        <Button type="submit">{i18n.xl("Use security key")}</Button>
      </Form>
    {/if}
    {#if signIn.totp}
      <Form label={i18n.xl("Authenticator code")} method="post" action={SIGN_IN_ACTION} onsubmit={post}>
        <HiddenInput name="csrf_token_form" value={signIn.csrf_token} />
        <HiddenInput name="user_role" value="api" />
        <HiddenInput name="mfa_type" value="TOTP" />
        <p>{i18n.xl("Enter the code from your authenticator app")}</p>
        <Field label={i18n.xl("Code")} inputId="code" required>
          <TextInput id="code" name="mfa_token" label={i18n.xl("Code")} inputmode="numeric" autocomplete="one-time-code" required />
        </Field>
        <Button type="submit">{i18n.xl("Verify")}</Button>
      </Form>
    {/if}
  {:else}
    <Form label={i18n.xl("Sign in")} method="post" action={SIGN_IN_ACTION} onsubmit={post}>
      <HiddenInput name="csrf_token_form" value={signIn.csrf_token} />
      <Field label={i18n.xl("Username")} inputId="username" required>
        <TextInput id="username" name="username" label={i18n.xl("Username")} autocomplete="username" required />
      </Field>
      <Field label={i18n.xl("Password")} inputId="password" required>
        <PasswordInput id="password" name="password" label={i18n.xl("Password")} required />
      </Field>
      {#if signIn.ask_email}
        <Field label={i18n.xl("Email")} inputId="email" required>
          <TextInput id="email" name="email" type="email" label={i18n.xl("Email")} autocomplete="email" required />
        </Field>
      {/if}
      {#if signIn.patients}
        <Fieldset legend={i18n.xl("Sign in as")}>
          <label><RadioInput name="user_role" value="api" label={i18n.xl("Staff")} checked /> {i18n.xl("Staff")}</label>
          <label><RadioInput name="user_role" value="portal-api" label={i18n.xl("Patient")} /> {i18n.xl("Patient")}</label>
        </Fieldset>
      {:else}
        <HiddenInput name="user_role" value="api" />
      {/if}
      <label><CheckboxInput name="persist_login" value="1" label={i18n.xl("Remember me")} /> {i18n.xl("Remember me")}</label>
      <Button type="submit">{i18n.xl("Sign in")}</Button>
    </Form>
  {/if}
{/if}
