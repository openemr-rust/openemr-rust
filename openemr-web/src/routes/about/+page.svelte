<!--
  About (UI8.33): the version (AP6.22) and the registration (AP6.23), as
  OpenEMR's main/about_page.php shows its version.
-->
<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { readRegistration, readVersion, versionString, type Version } from "#lib/about.ts";

  let version: Version | null = $state(null);
  let registration = $state("");
  let failed = $state(false);

  onMount(async () => {
    const [read, registered] = await Promise.all([readVersion(), readRegistration()]);
    if (read.kind === "signed-out" || registered.kind === "signed-out") {
      await goto("/login");
      return;
    }
    if (read.kind === "done") {
      version = read.value;
    } else {
      failed = true;
    }
    registration = registered.kind === "done" ? registered.value : "";
  });
</script>

<svelte:head>
  <title>{i18n.xl("About")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("About")}</h1>
<p>{i18n.xl("A rewrite of OpenEMR in progress. Not for production use.")}</p>
<p>{i18n.xl("Not certified, and not for real patient data.")}</p>
<p>{i18n.xl("Not affiliated with, endorsed by, or supported by the OpenEMR project or the OpenEMR Foundation.")}</p>
{#if failed}
  <p role="alert">{i18n.xl("The version could not be read.")}</p>
{:else if version}
  <dl>
    <dt>{i18n.xl("Version")}</dt>
    <dd>{versionString(version)}</dd>
    <dt>{i18n.xl("Database Version")}</dt>
    <dd>{version.v_database}</dd>
    <dt>{i18n.xl("Access Control Version")}</dt>
    <dd>{version.v_acl}</dd>
    {#if registration}
      <dt>{i18n.xl("Registration")}</dt>
      <dd>{i18n.xl(registration)}</dd>
    {/if}
  </dl>
{/if}
