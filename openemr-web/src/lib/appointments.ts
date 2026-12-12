// A patient's appointments (UI8.13): `GET /api/patient/:pid/appointment` (AP6.73).
import { get, getList, send, type Reply, type Sent } from "./api.ts";

/** An appointment as the list shows one (AP6.73; the members it shows). */
export type Appointment = {
  pc_eid: number;
  pc_eventDate: string | null;
  pc_startTime: string | null;
  pc_title: string | null;
  pc_apptstatus: string | null;
  pce_aid_fname: string | null;
  pce_aid_lname: string | null;
  facility_name: string | null;
};

/** An appointment as the day's calendar shows one (AP6.73: every value is text there). */
export type Booking = Omit<Appointment, "pc_eid"> & {
  pc_eid: string;
  fname: string | null;
  lname: string | null;
  puuid: string | null;
};

/** The appointments of one day, `YYYY-MM-DD`, earliest first (AP6.130, UI8.27). */
export async function listDay(date: string, fetcher: typeof fetch = fetch): Promise<Reply<Booking[]>> {
  const reply = await get<Booking[]>("/appointment", { date }, fetcher);
  if (reply.kind !== "done") {
    return reply;
  }
  return { kind: "done", value: [...reply.value].sort((a, b) => (a.pc_startTime ?? "").localeCompare(b.pc_startTime ?? "")) };
}

/** The day before or after `date` (`YYYY-MM-DD`), by `step` days. */
export function dayAfter(date: string, step: number): string {
  const [year, month, day] = date.split("-").map(Number);
  const moved = new Date(Date.UTC(year ?? 1970, (month ?? 1) - 1, (day ?? 1) + step));
  return moved.toISOString().slice(0, 10);
}

/**
 * The Monday on or before `date`: OpenEMR's default first day of the week
 * (`first_day_week` 1, `library/globals.inc.php`), which the app cannot read.
 */
export function weekStart(date: string): string {
  const [year, month, day] = date.split("-").map(Number);
  const weekday = new Date(Date.UTC(year ?? 1970, (month ?? 1) - 1, day ?? 1)).getUTCDay();
  return dayAfter(date, -((weekday + 6) % 7));
}

/** The seven days from `start`. */
export const weekDays = (start: string): string[] => Array.from({ length: 7 }, (_, step) => dayAfter(start, step));

/** The appointments of the seven days from `start`, by day and then time; the first failure is the answer. */
export async function listWeek(start: string, fetcher: typeof fetch = fetch): Promise<Reply<Booking[]>> {
  const replies = await Promise.all(weekDays(start).map((date) => listDay(date, fetcher)));
  const failed = replies.find((reply) => reply.kind !== "done");
  return failed ?? { kind: "done", value: replies.flatMap((reply) => (reply.kind === "done" ? reply.value : [])) };
}

/** Today in the browser's own zone, `YYYY-MM-DD`. */
export function today(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** The patient's name, "First Last", whichever parts there are. */
export const patientOf = (b: Pick<Booking, "fname" | "lname">): string => [b.fname, b.lname].filter((part) => part).join(" ");

/** The patient's appointments, a bare list in the order of their numbers; none is `404`. */
export async function listAppointments(pid: number | string, fetcher: typeof fetch = fetch): Promise<Reply<Appointment[]>> {
  const reply = await getList<Appointment>(`/patient/${encodeURIComponent(String(pid))}/appointment`, fetcher);
  // Soonest last: the newest date and time first reads as what is next.
  return reply.kind === "done" ? { kind: "done", value: [...reply.value].sort((a, b) => when(b).localeCompare(when(a))) } : reply;
}

/** Delete one of the patient's appointments (AP6.76, UI8.29). */
export const removeAppointment = (pid: number | string, eid: number | string, fetcher: typeof fetch = fetch): Promise<Sent> =>
  send("DELETE", `/patient/${encodeURIComponent(String(pid))}/appointment/${encodeURIComponent(String(eid))}`, {}, fetcher);

const when = (a: Pick<Appointment, "pc_eventDate" | "pc_startTime">): string => `${a.pc_eventDate ?? ""} ${a.pc_startTime ?? ""}`;

/** "2025-03-04 09:30" from the date and the start time. */
export const startOf = (a: Pick<Appointment, "pc_eventDate" | "pc_startTime">): string =>
  `${a.pc_eventDate ?? ""} ${(a.pc_startTime ?? "").slice(0, 5)}`.trim();

/** The provider's name, "First Last", whichever parts there are. */
export const providerOf = (a: Pick<Appointment, "pce_aid_fname" | "pce_aid_lname">): string =>
  [a.pce_aid_fname, a.pce_aid_lname].filter((part) => part).join(" ");
