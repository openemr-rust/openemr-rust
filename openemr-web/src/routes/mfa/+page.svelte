<script lang="ts">
  import { i18n } from "#lib/i18n.svelte.ts";
  import { focusOn, refocus } from "#lib/focus.ts";
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import {
    Button,
    ErrorMessage,
    Field,
    Form,
    PasswordInput,
    QrCodeImage,
    TextInput,
  } from "@lilydesignsystem/svelte-headless";
  import {
    confirmTotp,
    deleteRegistration,
    registrations,
    session,
    startTotp,
    type Registration,
    type Signed,
    type TotpStart,
  } from "#lib/auth.ts";

  let signed = $state<Signed | null>(null);
  let list: Registration[] = $state([]);
  let password = $state("");
  let code = $state("");
  let started = $state<TotpStart | null>(null);
  let removing = $state<Registration | null>(null);
  let message = $state("");
  let notice = $state("");
  let busy = $state(false);

  const UNREACHABLE = "The service cannot be reached. Try again shortly.";
  const hasTotp = $derived(list.some((r) => r.method === "TOTP"));
  const qrSource = $derived(started ? "data:image/svg+xml;charset=utf-8," + encodeURIComponent(started.qr_svg) : "");

  async function refresh() {
    list = (await registrations()) ?? [];
  }

  onMount(async () => {
    signed = await session();
    if (!signed) {
      await goto("/login");
      return;
    }
    await refresh();
  });

  async function start() {
    if (!signed) return;
    busy = true;
    message = "";
    const result = await startTotp(signed.csrf_token, password);
    password = "";
    busy = false;
    if (result.kind === "done") {
      started = result.value;
      void focusOn("totp-code");
    } else {
      message = result.kind === "refused" ? result.message : UNREACHABLE;
    }
  }

  async function confirm() {
    if (!signed) return;
    busy = true;
    message = "";
    const result = await confirmTotp(signed.csrf_token, code.trim());
    code = "";
    busy = false;
    if (result.kind === "done") {
      started = null;
      notice = "Your authenticator app is registered.";
      await refresh();
      await refocus();
    } else {
      message = result.kind === "refused" ? result.message : UNREACHABLE;
    }
  }

  // The button that asked, to go back to on Cancel (UI8.3).
  let opener: EventTarget | null = null;

  function ask(registration: Registration, from: EventTarget | null) {
    removing = registration;
    message = "";
    opener = from;
    void focusOn("delete-password");
  }

  async function remove() {
    if (!signed || !removing) return;
    busy = true;
    message = "";
    const result = await deleteRegistration(signed.csrf_token, removing, password);
    password = "";
    busy = false;
    if (result.kind === "done") {
      removing = null;
      notice = "Delete successful.";
      await refresh();
      await refocus();
    } else {
      message = result.kind === "refused" ? result.message : UNREACHABLE;
    }
  }
</script>

<svelte:head>
  <title>{i18n.xl("Multi-factor authentication · OpenEMR Rust")}</title>
</svelte:head>

<h1>{i18n.xl("Multi-factor authentication")}</h1>
{#if notice}
  <p role="status">{i18n.xl(notice)}</p>
{/if}

<table>
  <caption>{i18n.xl("Your second factors")}</caption>
  <thead><tr><th scope="col">{i18n.xl("Method")}</th><th scope="col">{i18n.xl("Name")}</th><th scope="col">{i18n.xl("Action")}</th></tr></thead>
  <tbody>
    {#each list as registration (registration.method + registration.name)}
      <tr>
        <td>{registration.method}</td>
        <td>{registration.name}</td>
        <td><Button type="button" onclick={(event) => ask(registration, event.currentTarget)}>{i18n.xl("Delete")}</Button></td>
      </tr>
    {:else}
      <tr><td colspan="3">{i18n.xl("None registered.")}</td></tr>
    {/each}
  </tbody>
</table>

{#if removing}
  <Form label={i18n.xl("Delete a second factor")} onsubmit={remove}>
    <p>{i18n.xl("Enter your password to delete")} {removing.name}.</p>
    <Field label={i18n.xl("Password")} inputId="delete-password" required>
      <PasswordInput id="delete-password" label={i18n.xl("Password")} required bind:value={password} />
    </Field>
    {#if message}<ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>{/if}
    <Button type="submit" disabled={busy || !signed} disabledFocusable>{i18n.xl("Delete")}</Button>
    <Button type="button" onclick={() => { removing = null; void focusOn(opener as HTMLElement | null); }}>{i18n.xl("Cancel")}</Button>
  </Form>
{:else if started}
  <Form label={i18n.xl("Register an authenticator app")} onsubmit={confirm}>
    <p>{i18n.xl("Scan this code with your authenticator app, then enter the six-digit code it shows.")}</p>
    <QrCodeImage label={i18n.xl("QR code for your authenticator app")}>
      <img src={qrSource} alt={i18n.xl("QR code holding your new key")} width="200" height="200" />
    </QrCodeImage>
    <p>{i18n.xl("Or type the key:")} <code>{started.secret}</code></p>
    <Field label={i18n.xl("Code")} inputId="totp-code" required>
      <TextInput id="totp-code" label={i18n.xl("Code")} inputmode="numeric" autocomplete="one-time-code" maxlength={6} required bind:value={code} />
    </Field>
    {#if message}<ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>{/if}
    <Button type="submit" disabled={busy || !signed} disabledFocusable>{i18n.xl("Register")}</Button>
  </Form>
{:else if !hasTotp}
  <Form label={i18n.xl("Add an authenticator app")} onsubmit={start}>
    <p>{i18n.xl("To register your device, enter your password.")}</p>
    <Field label={i18n.xl("Password")} inputId="totp-password" required>
      <PasswordInput id="totp-password" label={i18n.xl("Password")} required bind:value={password} />
    </Field>
    {#if message}<ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>{/if}
    <Button type="submit" disabled={busy || !signed} disabledFocusable>{i18n.xl("Continue")}</Button>
  </Form>
{/if}
