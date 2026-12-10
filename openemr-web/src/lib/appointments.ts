// A patient's appointments (UI8.13): `GET /api/patient/:pid/appointment` (AP6.73).
import { BASE, type Reply } from "./api.ts";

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

const when = (a: Pick<Appointment, "pc_eventDate" | "pc_startTime">): string => `${a.pc_eventDate ?? ""} ${a.pc_startTime ?? ""}`;

/** "2025-03-04 09:30" from the date and the start time. */
export const startOf = (a: Pick<Appointment, "pc_eventDate" | "pc_startTime">): string =>
  `${a.pc_eventDate ?? ""} ${(a.pc_startTime ?? "").slice(0, 5)}`.trim();

/** The provider's name, "First Last", whichever parts there are. */
export const providerOf = (a: Pick<Appointment, "pce_aid_fname" | "pce_aid_lname">): string =>
  [a.pce_aid_fname, a.pce_aid_lname].filter((part) => part).join(" ");
