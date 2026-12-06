<script lang="ts">
  import "@lilydesignsystem/themes/light.css";
  import { Header, SkipLink } from "@lilydesignsystem/svelte-headless";
  import { onMount } from "svelte";
  import { i18n } from "#lib/i18n.svelte.ts";

  let { children } = $props();

  // The session's language (TR13.11): its translations and direction.
  onMount(() => {
    void i18n.load();
  });
  $effect(() => {
    document.documentElement.dir = i18n.direction;
  });
</script>

<SkipLink href="#main" label={i18n.xl("Skip to main content")} />
<Header label="OpenEMR Rust">
  <p>OpenEMR Rust</p>
</Header>
<main id="main">
  {@render children()}
</main>
