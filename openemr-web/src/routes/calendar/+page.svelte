<!--
  The day's appointments (UI8.27), the week's (UI8.30) and the month's (UI8.41):
  GET /api/appointment?date= (AP6.130).
-->
<script lang="ts">
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import { Button, DateInput, Field, Form, Table } from "@lilydesignsystem/svelte-headless";
  import { i18n } from "#lib/i18n.svelte.ts";
  import { shown, type Shown } from "#lib/api.ts";
  import Listing from "#lib/Listing.svelte";
  import { byProvider, dayAfter, listDay, listMonth, listWeek, monthStart, patientOf, providerOf, today, weekStart, type Booking } from "#lib/appointments.ts";
  import { patientPage } from "#lib/patient.ts";

  const DAY = /^\d{4}-\d{2}-\d{2}$/;
  const day = $derived.by(() => {
    const asked = page.url.searchParams.get("date") ?? "";
    return DAY.test(asked) ? asked : today();
  });
  type View = "day" | "week" | "month";
  const view: View = $derived.by(() => {
    const asked = page.url.searchParams.get("view");
    return asked === "week" || asked === "month" ? asked : "day";
  });
  const week = $derived(view === "week");
  // The day's providers side by side (UI8.44), kept as the day moves.
  const sideBySide = $derived(view === "day" && page.url.searchParams.get("by") === "provider");
  const month = $derived(view === "month");
  // The first day shown.
  const first = $derived(month ? monthStart(day) : week ? weekStart(day) : day);
  let bookings: Shown<Booking> = $state(null);
  let chosen = $state("");

  $effect(() => {
    const [date, start, shownView] = [day, first, view];
    chosen = date;
    bookings = null;
    const read = shownView === "month" ? listMonth : shownView === "week" ? listWeek : listDay;
    void read(start).then(async (reply) => {
      if (reply.kind === "signed-out") {
        await goto("/login");
      } else if (start === first && shownView === view) {
        bookings = shown(reply);
      }
    });
  });

  const calendarPage = (date: string, shownView: View = view, split: boolean = sideBySide) =>
    `/calendar?date=${encodeURIComponent(date)}${shownView === "day" ? (split ? "&by=provider" : "") : `&view=${shownView}`}`;
  const heading = $derived(month ? first.slice(0, 7) : week ? `${first} – ${dayAfter(first, 6)}` : day);
</script>

<svelte:head>
  <title>{i18n.xl("Calendar")} {heading} · OpenEMR Rust</title>
</svelte:head>

<h1>{i18n.xl("Calendar")}</h1>
<p>
  {#if month}
    <a href={calendarPage(monthStart(first, -1))}>{i18n.xl("Previous Month")}</a>
    <a href={calendarPage(today())}>{i18n.xl("This Month")}</a>
    <a href={calendarPage(monthStart(first, 1))}>{i18n.xl("Next Month")}</a>
  {:else if week}
    <a href={calendarPage(dayAfter(first, -7))}>{i18n.xl("Previous Week")}</a>
    <a href={calendarPage(today())}>{i18n.xl("This Week")}</a>
    <a href={calendarPage(dayAfter(first, 7))}>{i18n.xl("Next Week")}</a>
  {:else}
    <a href={calendarPage(dayAfter(day, -1))}>{i18n.xl("Previous Day")}</a>
    <a href={calendarPage(today())}>{i18n.xl("Today")}</a>
    <a href={calendarPage(dayAfter(day, 1))}>{i18n.xl("Next Day")}</a>
  {/if}
  {#if view !== "day"}
    <a href={calendarPage(day, "day")}>{i18n.xl("Day View")}</a>
  {:else if sideBySide}
    <a href={calendarPage(day, "day", false)}>{i18n.xl("One List")}</a>
  {:else}
    <a href={calendarPage(day, "day", true)}>{i18n.xl("By Provider")}</a>
  {/if}
  {#if view !== "week"}
    <a href={calendarPage(day, "week")}>{i18n.xl("Week View")}</a>
  {/if}
  {#if view !== "month"}
    <a href={calendarPage(day, "month")}>{i18n.xl("Month View")}</a>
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
    {#if sideBySide}
      <div style="display: flex; flex-wrap: wrap; gap: 1.5rem; align-items: flex-start">
        {#each byProvider(bookings) as group (group.provider)}
          {const name = $derived(group.provider || i18n.xl("No provider"))}
          <section aria-label={name}>
            <h3>{name}</h3>
            <Table label={`${i18n.xl("Appointments")} ${name}`}>
              <thead>
                <tr>
                  <th scope="col">{i18n.xl("Time")}</th>
                  <th scope="col">{i18n.xl("Patient")}</th>
                  <th scope="col">{i18n.xl("Title")}</th>
                  <th scope="col">{i18n.xl("Status")}</th>
                </tr>
              </thead>
              <tbody>
                {#each group.bookings as booking (booking.pc_eid)}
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
                    <td>{booking.pc_apptstatus ?? ""}</td>
                  </tr>
                {/each}
              </tbody>
            </Table>
          </section>
        {/each}
      </div>
    {:else}
    <Table label={i18n.xl("Appointments")}>
      <thead>
        <tr>
          {#if view !== "day"}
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
            {#if view !== "day"}
              <td><a href={calendarPage(booking.pc_eventDate ?? day, "day")}>{booking.pc_eventDate ?? ""}</a></td>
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
    {/if}
  {/snippet}
</Listing>
