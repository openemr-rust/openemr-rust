<script lang="ts">
  import { onMount } from "svelte";
  import { readiness, type Readiness } from "#lib/health.ts";

  let state: Readiness | "checking" = $state("checking");

  onMount(async () => {
    state = await readiness();
  });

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
<p>A rewrite of OpenEMR in progress. Not for production use.</p>
<p role="status">{text[state]}</p>
