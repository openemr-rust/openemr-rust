<script lang="ts">
  import { goto } from "$app/navigation";
  import { Button, ErrorMessage, Field, Form, PasswordInput, Select, TextInput } from "@lilydesignsystem/svelte-headless";
  import { answerChallenge, answerU2f, login, REFUSED, type Challenge, type ChallengeResult, type Signed } from "#lib/auth.ts";
  import { askSecurityKey } from "#lib/u2f.ts";
  import { loadLoginLanguages, type LoginLanguages } from "#lib/translation.ts";
  import { onMount } from "svelte";
  import { focusOn } from "#lib/focus.ts";
  import { i18n } from "#lib/i18n.svelte.ts";

  let username = $state("");
  let password = $state("");
  let code = $state("");
  let challenge: Challenge | null = $state(null);
  let message = $state("");
  let busy = $state(false);
  let languages: LoginLanguages | null = $state(null);
  let language = $state("");

  // OpenEMR's menu, or its hidden default (TR13.9, TR13.10).
  onMount(async () => {
    languages = await loadLoginLanguages();
    if (languages) {
      language = String(languages.default_id);
    }
  });

  const UNREACHABLE = "The service cannot be reached. Try again shortly.";

  async function signedIn(signed: Signed) {
    // The language chosen at sign-in (TR13.10, TR13.11).
    await i18n.load();
    await goto(signed.password_expired ? "/password" : "/");
  }

  async function submit() {
    busy = true;
    message = "";
    const result = await login(username, password, fetch, language === "" ? undefined : language);
    // The password leaves memory as soon as it has been sent.
    password = "";
    busy = false;
    if (result.kind === "signed") {
      await signedIn(result.signed);
    } else if (result.kind === "challenge") {
      challenge = result.challenge;
      void focusOn("totp", "u2f");
    } else if (result.kind === "refused") {
      message = result.message;
    } else {
      message = UNREACHABLE;
    }
  }

  async function submitCode() {
    if (!challenge) {
      return;
    }
    busy = true;
    message = "";
    const result = await answerChallenge(challenge.challenge_id, code.trim());
    code = "";
    busy = false;
    await answered(result);
  }

  async function useSecurityKey() {
    if (!challenge?.u2f) {
      return;
    }
    busy = true;
    message = "";
    const assertion = await askSecurityKey(challenge.u2f);
    if (!assertion) {
      busy = false;
      message = "The security key did not answer. Try again.";
      return;
    }
    const result = await answerU2f(challenge.challenge_id, assertion);
    busy = false;
    await answered(result);
  }

  async function answered(result: ChallengeResult) {
    if (result.kind === "signed") {
      await signedIn(result.signed);
    } else if (result.kind === "wrong") {
      message = result.message;
    } else if (result.kind === "expired") {
      challenge = null;
      message = REFUSED;
      void focusOn("username");
    } else {
      message = UNREACHABLE;
    }
  }
</script>

<svelte:head>
  <title>{i18n.xl("Sign in")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Sign in")}</h1>
{#if challenge?.u2f && challenge.methods.includes("U2F")}
  <Form label={i18n.xl("Security key")} onsubmit={useSecurityKey}>
    <p>{i18n.xl("Insert your security key, then press its button when it flashes.")}</p>
    {#if message && !challenge.methods.includes("TOTP")}
      <ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>
    {/if}
    <Button type="submit" id="u2f" disabled={busy} disabledFocusable>{i18n.xl("Use security key")}</Button>
  </Form>
{/if}
{#if challenge && challenge.methods.includes("TOTP")}
  <Form label={i18n.xl("Authenticator code")} onsubmit={submitCode}>
    <p>{i18n.xl("Enter the six-digit code from your authenticator app.")}</p>
    <Field label={i18n.xl("Code")} inputId="totp" required>
      <TextInput id="totp" label={i18n.xl("Code")} inputmode="numeric" autocomplete="one-time-code" maxlength={6} required bind:value={code} />
    </Field>
    {#if message}
      <ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>
    {/if}
    <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Verify")}</Button>
  </Form>
{:else if challenge && !challenge.u2f}
  <p role="alert">{i18n.xl("Your account needs a security key, which this version cannot use yet. Ask an administrator.")}</p>
{:else if !challenge}
  <Form label={i18n.xl("Sign in")} onsubmit={submit}>
    <Field label={i18n.xl("Username")} inputId="username" required>
      <TextInput id="username" label={i18n.xl("Username")} autocomplete="username" required bind:value={username} />
    </Field>
    <Field label={i18n.xl("Password")} inputId="password" required>
      <PasswordInput id="password" label={i18n.xl("Password")} required bind:value={password} />
    </Field>
    {#if languages?.show_menu}
      <Field label={i18n.xl("Language")} inputId="language">
        <Select id="language" label={i18n.xl("Language")} bind:value={language}>
          <option value={String(languages.default_id)}>{i18n.xl("Default")} - {i18n.xl(languages.default_name)}</option>
          {#each languages.languages as offered (offered.lang_id)}
            <option value={String(offered.lang_id)}>{offered.label}</option>
          {/each}
        </Select>
      </Field>
    {/if}
    {#if message}
      <ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>
    {/if}
    <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Sign in")}</Button>
  </Form>
{/if}
