<!--
  The day's appointments (UI8.27): GET /api/appointment?date= (AP6.130).
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button, DateInput, Field, Form, Table } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { shown, type Shown } from "#lib/api.ts";
  import Listing from "#lib/Listing.svelte";
  import { dayAfter, listDay, patientOf, providerOf, today, type Booking } from "#lib/appointments.ts";
  import { patientPage } from "#lib/patient.ts";

  const DAY = /^\d{4}-\d{2}-\d{2}$/;
  const day = $derived.by(() => {
    const asked = page.url.searchParams.get("date") ?? "";
    return DAY.test(asked) ? asked : today();
  });
  let bookings: Shown<Booking> = $state(null);
  let chosen = $state("");

  $effect(() => {
    const date = day;
    chosen = date;
    bookings = null;
    void listDay(date).then(async (reply) => {
      if (reply.kind === "signed-out") {
        await goto("/login");
      } else if (date === day) {
        bookings = shown(reply);
      }
    });
  });

  const dayPage = (date: string) => `/calendar?date=${encodeURIComponent(date)}`;
</script>

<svelte:head>
  <title>{i18n.xl("Calendar")} {day} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Calendar")}</h1>
<p>
  <a href={dayPage(dayAfter(day, -1))}>{i18n.xl("Previous Day")}</a>
  <a href={dayPage(today())}>{i18n.xl("Today")}</a>
  <a href={dayPage(dayAfter(day, 1))}>{i18n.xl("Next Day")}</a>
</p>
<Form label={i18n.xl("Choose a day")} onsubmit={() => goto(dayPage(chosen))}>
  <Field label={i18n.xl("Date")} inputId="calendar-date" required>
    <DateInput id="calendar-date" label={i18n.xl("Date")} required bind:value={chosen} />
  </Field>
  <Button type="submit">{i18n.xl("Show")}</Button>
</Form>
<Listing heading={`${i18n.xl("Appointments")} ${day}`} list={bookings} denied="You do not have permission to view appointments." failed="The appointments could not be read." empty="No appointments">
  {#snippet rows(bookings)}
    <Table label={i18n.xl("Appointments")}>
      <thead>
        <tr>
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
