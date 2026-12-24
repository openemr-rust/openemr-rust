<!--
  A button that asks before it acts (UI8.20, UI8.21, UI8.29, UI8.35): pressed,
  it is replaced by the question with its two answers. The focus goes to the
  answer that changes nothing, then back to the button, or to the list's
  heading when the button has gone with its entry (UI8.3).
-->
<script lang="ts">
  import { getContext } from "svelte";
  import { Button } from "@lilydesignsystem/svelte-headless";
  import { focusOn, HEADING, refocus } from "#lib/focus.ts";
  import { i18n } from "#lib/i18n.svelte.ts";

  let {
    action,
    subject,
    question,
    yes,
    onyes,
  }: {
    /** The button's word, as "Delete". */
    action: string;
    /** What it acts on, to name the button by. */
    subject: string;
    question: string;
    /** The answer that acts, as "Yes, delete". */
    yes: string;
    onyes: () => Promise<void>;
  } = $props();

  let asking = $state(false);
  let busy = $state(false);
  let place: HTMLElement | undefined = $state();
  const heading = getContext<(() => HTMLElement | undefined) | undefined>(HEADING);
  const name = $derived(`${i18n.xl(action)} ${subject}`);

  function ask() {
    asking = true;
    void focusOn(() => place?.querySelector<HTMLElement>("button:last-of-type"));
  }

  function keep() {
    asking = false;
    void focusOn(() => place?.querySelector("button"));
  }

  async function agree() {
    busy = true;
    await onyes();
    busy = false;
    asking = false;
    await refocus(() => place?.querySelector("button"), heading);
  }
</script>

<span bind:this={place}>
  {#if asking}
    <span role="group" aria-label={name}>
      {i18n.xl(question)}
      <Button type="button" disabled={busy} disabledFocusable onclick={agree}>{i18n.xl(yes)}</Button>
      <Button type="button" disabled={busy} disabledFocusable onclick={keep}>{i18n.xl("Keep")}</Button>
    </span>
  {:else}
    <Button type="button" aria-label={name} onclick={ask}>{i18n.xl(action)}</Button>
  {/if}
</span>
