<script lang="ts">
  import "@lilydesignsystem/themes/light.css";
  import { Header, SkipLink } from "@lilydesignsystem/svelte-headless";

  let { children } = $props();
</script>

<SkipLink href="#main" label="Skip to main content" />
<Header label="OpenEMR Rust">
  <p>OpenEMR Rust</p>
</Header>
<main id="main">
  {@render children()}
</main>
