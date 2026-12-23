<!--
  A patient's vitals over time (UI8.42), as OpenEMR's encounter/trend_form.php
  tabulates them: FHIR vital-signs observations (FH7.60), one row a time.
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button, Table } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { UUID } from "#lib/patient.ts";
  import { patientPage } from "#lib/patient.ts";
  import { chartLines, seriesOf, vitalsHistory, whenOf, type History } from "#lib/vitals.ts";

  // The chart's box, in the SVG's own units.
  const [WIDTH, HEIGHT, PAD] = [480, 240, 24];
  // The measurement whose graph is shown (UI8.43).
  let graphed: string | null = $state(null);

  const id = $derived(page.url.searchParams.get("id") ?? "");
  // Not read yet (`null`), read, or why it cannot be shown.
  let found: History | "denied" | "unavailable" | "no-patient" | null = $state(null);

  $effect(() => {
    const asked = id;
    found = null;
    if (!UUID.test(asked)) {
      found = "no-patient";
      return;
    }
    void vitalsHistory(asked).then(async (reply) => {
      if (reply.kind === "signed-out") {
        await goto("/login");
      } else if (asked === id) {
        found = reply.kind === "done" ? reply.value : reply.kind === "forbidden" ? "denied" : "unavailable";
      }
    });
  });
</script>

<svelte:head>
  <title>{i18n.xl("Vitals")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Vitals")}</h1>
{#if found === "no-patient"}
  <p role="alert">{i18n.xl("No patient was chosen.")}</p>
{:else}
  <p><a href={patientPage(id)}>{i18n.xl("Demographics")}</a></p>
  {#if found === "denied"}
    <p>{i18n.xl("You do not have permission to view vitals.")}</p>
  {:else if found === "unavailable"}
    <p role="alert">{i18n.xl("The vitals could not be read.")}</p>
  {:else if found && found.times.length === 0}
    <p>{i18n.xl("No vitals have been documented.")}</p>
  {:else if found}
    {const table = $derived(found)}
    <p>
      {#each table.names as name (name)}
        <Button type="button" aria-pressed={graphed === name} onclick={() => (graphed = graphed === name ? null : name)}>
          {i18n.xl("Graph")} {name}
        </Button>
      {/each}
    </p>
    {#if graphed}
      {const series = $derived(seriesOf(table, graphed))}
      {const drawn = $derived(chartLines(series, WIDTH, HEIGHT, PAD))}
      <figure>
        <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} width="100%" style="max-width: 36rem" role="img" aria-label={`${graphed}: ${series.points.length} ${i18n.xl("readings")}, ${drawn.low} – ${drawn.high}`}>
          <line x1={PAD} y1={HEIGHT - PAD} x2={WIDTH - PAD} y2={HEIGHT - PAD} stroke="currentColor" stroke-width="1" />
          <line x1={PAD} y1={PAD} x2={PAD} y2={HEIGHT - PAD} stroke="currentColor" stroke-width="1" />
          <text x="2" y={PAD} font-size="12" fill="currentColor">{drawn.high}</text>
          <text x="2" y={HEIGHT - PAD} font-size="12" fill="currentColor">{drawn.low}</text>
          {#each drawn.lines as points, k (k)}
            <polyline {points} fill="none" stroke="currentColor" stroke-width="2" stroke-dasharray={k === 0 ? "" : "6 4"} />
          {/each}
          {#each drawn.dots as dot, k (k)}
            <circle cx={dot.x} cy={dot.y} r="4" fill="currentColor"><title>{dot.title}</title></circle>
          {/each}
        </svg>
        <figcaption>
          {graphed}, {whenOf(series.points[0]?.date ?? "")} – {whenOf(series.points.at(-1)?.date ?? "")}
        </figcaption>
      </figure>
    {/if}
    <Table label={i18n.xl("Vitals")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Date")}</th>
          {#each table.names as name (name)}
            <th scope="col">{name}</th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each table.times as time (time.date)}
          <tr>
            <th scope="row">{whenOf(time.date)}</th>
            {#each table.names as name (name)}
              <td>{time.values[name] ?? ""}</td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
{/if}
