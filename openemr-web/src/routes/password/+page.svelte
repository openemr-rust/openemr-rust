<script lang="ts">
  import { i18n } from "#lib/i18n.svelte.ts";
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { Button, ErrorMessage, Field, Form, PasswordInput, SuccessPanel } from "@lilydesignsystem/svelte-headless";
  import { changePassword, session, type Signed } from "#lib/auth.ts";
  import { focusOn } from "#lib/focus.ts";

  let signed: Signed | null = $state(null);
  let current = $state("");
  let next = $state("");
  let repeat = $state("");
  let message = $state("");
  let changed = $state(false);
  let busy = $state(false);

  onMount(async () => {
    signed = await session();
    if (!signed) {
      await goto("/login");
    }
  });

  async function submit() {
    message = "";
    if (!signed) {
      return;
    }
    if (next !== repeat) {
      message = "The new passwords do not match.";
      return;
    }
    busy = true;
    const result = await changePassword(signed.csrf_token, current, next);
    // The passwords leave memory as soon as they have been sent.
    current = "";
    next = "";
    repeat = "";
    busy = false;
    if (result.kind === "changed") {
      changed = true;
      void focusOn();
    } else if (result.kind === "refused") {
      message = result.message;
    } else {
      message = "The service cannot be reached. Try again shortly.";
    }
  }
</script>

<svelte:head>
  <title>{i18n.xl("Change password · OpenEMR Rust")}</title>
</svelte:head>

<h1>{i18n.xl("Change password")}</h1>
{#if changed}
  <SuccessPanel label={i18n.xl("Password changed")}>
    <p>{i18n.xl("Your password has been changed.")}</p>
    <p><a href="/">{i18n.xl("Continue")}</a></p>
  </SuccessPanel>
{:else}
  {#if signed?.password_expired}
    <p role="status">{i18n.xl("Your password has expired. Change it now; after the grace time you will not be able to sign in.")}</p>
  {/if}
  <Form label={i18n.xl("Change password")} onsubmit={submit}>
    <Field label={i18n.xl("Current password")} inputId="current-password" required>
      <PasswordInput id="current-password" label={i18n.xl("Current password")} required bind:value={current} />
    </Field>
    <Field label={i18n.xl("New password")} inputId="new-password" required>
      <PasswordInput id="new-password" label={i18n.xl("New password")} autocomplete="new-password" required bind:value={next} />
    </Field>
    <Field label={i18n.xl("New password again")} inputId="repeat-password" required>
      <PasswordInput id="repeat-password" label={i18n.xl("New password again")} autocomplete="new-password" required bind:value={repeat} />
    </Field>
    {#if message}
      <ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>
    {/if}
    <!-- Disabled until the session has loaded: before then a submit would do nothing. -->
    <Button type="submit" disabled={busy || !signed} disabledFocusable>{i18n.xl("Change password")}</Button>
  </Form>
{/if}
