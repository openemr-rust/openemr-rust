// A patient's appointments (UI8.13): `GET /api/patient/:pid/appointment` (AP6.73).
import { BASE, get, send, type Reply, type Sent } from "./api.ts";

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

/** Today in the browser's own zone, `YYYY-MM-DD`. */
export function today(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** The patient's name, "First Last", whichever parts there are. */
export const patientOf = (b: Pick<Booking, "fname" | "lname">): string => [b.fname, b.lname].filter((part) => part).join(" ");

/** The patient's appointments, a bare list in the order of their numbers; none is `404`. */
export async function listAppointments(pid: number | string, fetcher: typeof fetch = fetch): Promise<Reply<Appointment[]>> {
  let response: Response;
  try {
    response = await fetcher(`${BASE}/patient/${encodeURIComponent(String(pid))}/appointment`, {
      headers: { accept: "application/json" },
      credentials: "same-origin",
    });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.status === 401) {
    return { kind: "signed-out" };
  }
  if (response.status === 403) {
    return { kind: "forbidden" };
  }
  if (response.status === 404) {
    return { kind: "done", value: [] };
  }
  if (!response.ok) {
    return { kind: "refused", status: response.status, message: "The request was refused." };
  }
  const rows = (await response.json()) as Appointment[];
  // Soonest last: the newest date and time first reads as what is next.
  return { kind: "done", value: [...rows].sort((a, b) => when(b).localeCompare(when(a))) };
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
