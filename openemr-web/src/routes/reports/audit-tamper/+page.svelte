<script lang="ts">
  import { onMount } from "svelte";
  import { goto } from "$app/navigation";
  import {
    Button,
    CheckboxInput,
    DateTimeLocalInput,
    ErrorMessage,
    Field,
    Form,
    Table,
    TextInput,
  } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { displayComment, localDate, logType, serviceDate, tamperReport, type TamperReport } from "#lib/audit.ts";

  let start = $state("");
  let end = $state("");
  let patient = $state("");
  let checksums = $state(false);
  let sortby = $state("");
  let report: TamperReport | null = $state(null);
  let message = $state("");
  let forbidden = $state(false);
  let busy = $state(false);

  async function load() {
    if (busy) return;
    busy = true;
    report = null;
    message = "";
    try {
      const result = await tamperReport({
        start_date: serviceDate(start),
        end_date: serviceDate(end),
        form_pid: patient.trim(),
        sortby,
      });
      if (result.kind === "done") {
        report = result.report;
        start = localDate(result.report.start_date);
        end = localDate(result.report.end_date);
      } else if (result.kind === "signed-out") {
        await goto("/login");
      } else if (result.kind === "forbidden") {
        forbidden = true;
      } else if (result.kind === "refused") {
        report = null;
        message = result.message;
      } else {
        message = "The service cannot be reached. Try again shortly.";
      }
    } finally {
      busy = false;
    }
  }

  function sortBy(name: string) {
    sortby = name;
    return load();
  }

  const sortable: [string, string, string][] = [
    ["date", "Date", "Sort by date/time"],
    ["user", "User", "Sort by User"],
    ["patient_id", "PatientID", "Sort by PatientID"],
    ["comments", "Comments", "Sort by Comments"],
  ];

  onMount(load);
</script>

<svelte:head>
  <title>{i18n.xl("Audit Log Tamper Report")} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Audit Log Tamper Report")}</h1>
{#if forbidden}
  <p role="alert">{i18n.xl("You do not have permission to view this report.")}</p>
{:else}
  <Form label={i18n.xl("Audit Log Tamper Report")} onsubmit={load}>
    <Field label={i18n.xl("Start Date")} inputId="start-date">
      <DateTimeLocalInput id="start-date" label={i18n.xl("Start Date")} step="1" disabled={busy} bind:value={start} />
    </Field>
    <Field label={i18n.xl("End Date")} inputId="end-date">
      <DateTimeLocalInput id="end-date" label={i18n.xl("End Date")} step="1" disabled={busy} bind:value={end} />
    </Field>
    <Field label={i18n.xl("Patient ID")} inputId="patient-id">
      <TextInput id="patient-id" label={i18n.xl("Patient ID")} inputmode="numeric" disabled={busy} bind:value={patient} />
    </Field>
    <Field label={i18n.xl("Include Checksum")} inputId="include-checksum">
      <CheckboxInput id="include-checksum" label={i18n.xl("Include Checksum")} bind:checked={checksums} />
    </Field>
    {#if message}
      <ErrorMessage role="alert">{i18n.xl(message)}</ErrorMessage>
    {/if}
    <Button type="submit" disabled={busy} disabledFocusable>{i18n.xl("Refresh")}</Button>
  </Form>

  {#if report}
    {#if !report.complete}
      <p role="alert">
        {i18n.xl("There are more than 5000 entries, and only the first 5000 were checked. Choose a shorter range to check the rest.")}
      </p>
    {/if}
    {#if report.lines.length > 0}
      <p role="status">{i18n.xl("Following rows in the audit log have been tampered")}</p>
    {/if}
    <Table label={i18n.xl("Audit Log Tamper Report")}>
      <thead>
        <tr>
          <th scope="col">{i18n.xl("Log Types")}</th>
          <th scope="col">{i18n.xl("ID")}</th>
          {#each sortable as [name, heading, hint] (name)}
            <th scope="col" aria-sort={sortby === name ? "ascending" : undefined}>
              <button type="button" onclick={() => sortBy(name)} title={i18n.xl(hint)}>{i18n.xl(heading)}</button>
            </th>
          {/each}
          {#if checksums}
            <th scope="col" aria-sort={sortby === "checksum" ? "ascending" : undefined}>
              <button type="button" onclick={() => sortBy("checksum")} title={i18n.xl("Sort by New Checksum")}
                >{i18n.xl("Tampered Checksum")}</button
              >
            </th>
            <th scope="col">{i18n.xl("Original Checksum")}</th>
          {/if}
        </tr>
      </thead>
      <tbody>
        {#each report.lines as line, i (i)}
          {#if line.kind === "deleted"}
            <tr>
              <td colspan={checksums ? 8 : 6}>{i18n.xl("The log entry with following id has been deleted")}: {line.log_id}</td>
            </tr>
          {:else}
            <tr>
              <td>{i18n.xl(logType(line))}</td>
              <td>{line.id}</td>
              <td>{line.date}</td>
              <td>{line.user}</td>
              <td>{line.patient_id}</td>
              <td>{displayComment(line.comments, i18n.xl)}</td>
              {#if checksums}
                <td>
                  {#if line.main}<div>{line.main.new}</div>{/if}
                  {#if line.api}<div>{line.api.new}</div>{/if}
                </td>
                <td>
                  {#if line.main}<div>{line.main.old}</div>{/if}
                  {#if line.api}<div>{line.api.old}</div>{/if}
                </td>
              {/if}
            </tr>
          {/if}
        {:else}
          <tr>
            <td colspan={checksums ? 8 : 6}>
              {report.complete
                ? i18n.xl("No audit log tampering detected in the selected date range.")
                : i18n.xl("No tampering among the entries checked.")}
            </td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/if}
{/if}
