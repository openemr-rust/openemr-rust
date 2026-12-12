<!--
  The day's appointments (UI8.27) and the week's (UI8.30): GET /api/appointment?date= (AP6.130).
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button, DateInput, Field, Form, Table } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { shown, type Shown } from "#lib/api.ts";
  import Listing from "#lib/Listing.svelte";
  import { dayAfter, listDay, listWeek, patientOf, providerOf, today, weekStart, type Booking } from "#lib/appointments.ts";
  import { patientPage } from "#lib/patient.ts";

  const DAY = /^\d{4}-\d{2}-\d{2}$/;
  const day = $derived.by(() => {
    const asked = page.url.searchParams.get("date") ?? "";
    return DAY.test(asked) ? asked : today();
  });
  const week = $derived(page.url.searchParams.get("view") === "week");
  // The first day shown, and the step the previous and next links take.
  const first = $derived(week ? weekStart(day) : day);
  const step = $derived(week ? 7 : 1);
  let bookings: Shown<Booking> = $state(null);
  let chosen = $state("");

  $effect(() => {
    const [date, start, weekly] = [day, first, week];
    chosen = date;
    bookings = null;
    void (weekly ? listWeek(start) : listDay(start)).then(async (reply) => {
      if (reply.kind === "signed-out") {
        await goto("/login");
      } else if (start === first && weekly === week) {
        bookings = shown(reply);
      }
    });
  });

  const calendarPage = (date: string, weekly: boolean = week) =>
    `/calendar?date=${encodeURIComponent(date)}${weekly ? "&view=week" : ""}`;
  const heading = $derived(week ? `${first} – ${dayAfter(first, 6)}` : day);
</script>

<svelte:head>
  <title>{i18n.xl("Calendar")} {heading} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Calendar")}</h1>
<p>
  {#if week}
    <a href={calendarPage(dayAfter(first, -step))}>{i18n.xl("Previous Week")}</a>
    <a href={calendarPage(today())}>{i18n.xl("This Week")}</a>
    <a href={calendarPage(dayAfter(first, step))}>{i18n.xl("Next Week")}</a>
    <a href={calendarPage(day, false)}>{i18n.xl("Day View")}</a>
  {:else}
    <a href={calendarPage(dayAfter(day, -step))}>{i18n.xl("Previous Day")}</a>
    <a href={calendarPage(today())}>{i18n.xl("Today")}</a>
    <a href={calendarPage(dayAfter(day, step))}>{i18n.xl("Next Day")}</a>
    <a href={calendarPage(day, true)}>{i18n.xl("Week View")}</a>
  {/if}
</p>
<Form label={i18n.xl("Choose a day")} onsubmit={() => goto(calendarPage(chosen))}>
  <Field label={i18n.xl("Date")} inputId="calendar-date" required>
    <DateInput id="calendar-date" label={i18n.xl("Date")} required bind:value={chosen} />
  </Field>
  <Button type="submit">{i18n.xl("Show")}</Button>
</Form>
<Listing heading={`${i18n.xl("Appointments")} ${heading}`} list={bookings} denied="You do not have permission to view appointments." failed="The appointments could not be read." empty="No appointments">
  {#snippet rows(bookings)}
    <Table label={i18n.xl("Appointments")}>
      <thead>
        <tr>
          {#if week}
            <th scope="col">{i18n.xl("Date")}</th>
          {/if}
          <th scope="col">{i18n.xl("Time")}</th>
          <th scope="col">{i18n.xl("Patient")}</th>
          <th scope="col">{i18n.xl("Title")}</th>
          <th scope="col">{i18n.xl("Provider")}</th>
          <th scope="col">{i18n.xl("Facility")}</th>
          <th scope="col">{i18n.xl("Status")}</th>
        </tr>
      </thead>
      <tbody>
        {#each bookings as booking (booking.pc_eid)}
          <tr>
            {#if week}
              <td><a href={calendarPage(booking.pc_eventDate ?? day, false)}>{booking.pc_eventDate ?? ""}</a></td>
            {/if}
            <td>{(booking.pc_startTime ?? "").slice(0, 5)}</td>
            <td>
              {#if booking.puuid}
                <a href={patientPage(booking.puuid)}>{patientOf(booking)}</a>
              {:else}
                {patientOf(booking)}
              {/if}
            </td>
            <td>{booking.pc_title ?? ""}</td>
            <td>{providerOf(booking)}</td>
            <td>{booking.facility_name ?? ""}</td>
            <td>{booking.pc_apptstatus ?? ""}</td>
          </tr>
        {/each}
      </tbody>
    </Table>
  {/snippet}
</Listing>
