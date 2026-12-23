<script lang="ts">
  import { onMount } from "svelte";
  import { Button } from "@lilydesignsystem/svelte-headless";
  import { readiness, type Readiness } from "#lib/health.ts";
  import { logout, session, type Signed } from "#lib/auth.ts";
  import { i18n } from "#lib/i18n.svelte.ts";

  let health: Readiness | "checking" = $state("checking");
  let signed: Signed | null = $state(null);

  onMount(async () => {
    [health, signed] = await Promise.all([readiness(), session()]);
  });

  async function signOut() {
    if (signed && (await logout(signed.csrf_token))) {
      signed = null;
      // Signed out: the session's language is gone (TR13.11).
      await i18n.load();
    }
  }

  const text: Record<Readiness | "checking", string> = {
    checking: "Checking the service…",
    ready: "The service is ready.",
    unavailable: "The service is running, but its database is unavailable.",
    unreachable: "The service cannot be reached.",
  };
</script>

<svelte:head>
  <title>OpenEMR Rust</title>
</svelte:head>

<h1>OpenEMR Rust</h1>
<p>{i18n.xl("A rewrite of OpenEMR in progress. Not for production use.")}</p>
<p role="status">{i18n.xl(text[health])}</p>
{#if signed}
  <p>{i18n.xl("Signed in as")} {signed.username} ({signed.group}).</p>
  {#if signed.password_expired}
    <p role="alert">{i18n.xl("Your password has expired.")} <a href="/password">{i18n.xl("Change it now")}</a>.</p>
  {:else}
    <p><a href="/password">{i18n.xl("Change password")}</a></p>
    <p><a href="/patients">{i18n.xl("Patient Finder")}</a></p>
    <p><a href="/mfa">{i18n.xl("Multi-factor authentication")}</a></p>
  {/if}
  <Button onclick={signOut}>{i18n.xl("Sign out")}</Button>
{:else}
  <p><a href="/login">{i18n.xl("Sign in")}</a></p>
{/if}
