<!--
  One list of a screen, as UI8.12 words it: a heading, then the rows, or why
  there are none ("None recorded", not allowed to view it, or not readable).
-->
<script lang="ts" generics="T">
  import { setContext, type Snippet } from "svelte";
  import { HEADING } from "#lib/focus.ts";
  import { i18n } from "#lib/i18n.svelte.ts";
  import type { Shown } from "#lib/api.ts";

  let {
    heading,
    list,
    denied = "You do not have permission to view this list.",
    failed = "The list could not be read.",
    empty = "None recorded",
    rows,
  }: {
    /** The heading, already translated. */
    heading: string;
    list: Shown<T>;
    denied?: string;
    failed?: string;
    empty?: string;
    rows: Snippet<[T[]]>;
  } = $props();

  // Where the focus goes when an entry's own button has gone with it (UI8.3).
  let title: HTMLElement | undefined = $state();
  setContext(HEADING, () => title);
</script>

<h2 bind:this={title}>{heading}</h2>
{#if list === "denied"}
  <p>{i18n.xl(denied)}</p>
{:else if list === "unavailable"}
  <p role="alert">{i18n.xl(failed)}</p>
{:else if list && list.length === 0}
  <p>{i18n.xl(empty)}</p>
{:else if list}
  {@render rows(list)}
{/if}
