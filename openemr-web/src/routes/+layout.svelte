<script lang="ts">
  import "@lilydesignsystem/themes/light.css";
  import { Header, SkipLink } from "@lilydesignsystem/svelte-headless";
  import { onMount } from "svelte";
  import { beforeNavigate } from "$app/navigation";
  import { page } from "$app/state";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { allowed } from "#lib/auth.ts";
  import { guard } from "#lib/unsaved.ts";

  let { children } = $props();

  // The session's language (TR13.11): its translations and direction.
  onMount(() => {
    void i18n.load();
  });
  $effect(() => {
    document.documentElement.dir = i18n.direction;
  });

  // Typed text that is not saved is not left without asking (UI8.46).
  beforeNavigate((leaving) => guard(leaving, (question) => confirm(i18n.xl(question))));

  // The audit log tamper report is offered to whom OpenEMR's menu offers it,
  // `admin`/`super` (UI8.45); asked again on each page, as a sign-in or
  // sign-out changes the answer.
  let auditor = $state(false);
  $effect(() => {
    void page.url.pathname;
    void allowed("admin", "super").then((yes) => (auditor = yes));
  });
</script>

<SkipLink href="#main" label={i18n.xl("Skip to main content")} />
<Header label="OpenEMR Rust">
  <p>OpenEMR Rust</p>
</Header>
<nav aria-label={i18n.xl("Main")}>
  <a href="/">{i18n.xl("Home")}</a>
  <a href="/patients">{i18n.xl("Patient Finder")}</a>
  <a href="/new-patient">{i18n.xl("New Patient")}</a>
  <a href="/calendar">{i18n.xl("Calendar")}</a>
  {#if auditor}
    <a href="/reports/audit-tamper">{i18n.xl("Audit Log Tamper")}</a>
  {/if}
  <a href="/about">{i18n.xl("About")}</a>
</nav>
<main id="main">
  {@render children()}
</main>
