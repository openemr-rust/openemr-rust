// The audit log tamper report (AU5.14, AU5.15).

export type Mismatch = { old: string; new: string };

export type TamperLine =
  | { kind: "deleted"; log_id: number }
  | {
      kind: "changed";
      id: number;
      date: string;
      user: string;
      patient_id: string;
      comments: string;
      main: Mismatch | null;
      api: Mismatch | null;
    };

/** `complete` is false when only the first 5000 entries were checked (AU5.8). */
export type TamperReport = { start_date: string; end_date: string; lines: TamperLine[]; complete: boolean };

export type TamperQuery = {
  start_date?: string;
  end_date?: string;
  form_pid?: string;
  sortby?: string;
};

export type TamperResult =
  | { kind: "done"; report: TamperReport }
  | { kind: "signed-out" }
  | { kind: "forbidden" }
  | { kind: "refused"; message: string }
  | { kind: "unreachable" };

/** A `datetime-local` value (`YYYY-MM-DDThh:mm`, seconds optional) as the service takes it. */
export function serviceDate(local: string): string {
  if (local === "") {
    return "";
  }
  const [date, time = ""] = local.split("T");
  const full = time.length === 5 ? `${time}:00` : time;
  return `${date} ${full}`;
}

/** The service's `YYYY-MM-DD HH:MM:SS` as a `datetime-local` value. */
export function localDate(service: string): string {
  return service.replace(" ", "T");
}

function validLine(line: TamperLine | null): boolean {
  if (line?.kind === "deleted") return Number.isSafeInteger(line.log_id);
  if (line?.kind !== "changed") return false;
  const validMismatch = (value: Mismatch | null) =>
    value === null || (typeof value?.old === "string" && typeof value.new === "string");
  return Number.isSafeInteger(line.id) &&
    [line.date, line.user, line.patient_id, line.comments].every((value) => typeof value === "string") &&
    (line.main !== null || line.api !== null) && validMismatch(line.main) && validMismatch(line.api);
}

/** `GET /audit/tamper`; empty fields are left out. */
export async function tamperReport(query: TamperQuery, fetcher: typeof fetch = fetch): Promise<TamperResult> {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value) {
      params.set(key, value);
    }
  }
  let response: Response;
  try {
    response = await fetcher(`/audit/tamper?${params}`, { headers: { accept: "application/json" } });
  } catch {
    return { kind: "unreachable" };
  }
  if (response.status === 401) {
    return { kind: "signed-out" };
  }
  if (response.status === 403) {
    return { kind: "forbidden" };
  }
  if (response.status === 400) {
    const problem = await response.json().catch(() => ({}));
    return { kind: "refused", message: typeof problem?.detail === "string" ? problem.detail : "The report was refused." };
  }
  if (!response.ok) {
    return { kind: "unreachable" };
  }
  const report = await response.json().catch(() => null);
  if (typeof report?.start_date !== "string" || typeof report.end_date !== "string" ||
      typeof report.complete !== "boolean" || !Array.isArray(report.lines) ||
      !report.lines.every(validLine)) {
    return { kind: "unreachable" };
  }
  return { kind: "done", report };
}

/** "Main and API", "Main", or "API", as the page names a line's failures. */
export function logType(line: { main: Mismatch | null; api: Mismatch | null }): string {
  if (line.main && line.api) {
    return "Main and API";
  }
  return line.main ? "Main" : "API";
}

/**
 * A stored comment as the page shows it: base64-decoded (OpenEMR 6 and
 * later store them so), trimmed, bytes that are not UTF-8 shown as `?`
 * (`mb_convert_encoding`), and a leading "success" or "failure" and
 * " encounter" translated. A comment that is not base64 is shown as stored.
 */
export function displayComment(stored: string, xl: (s: string) => string): string {
  let text = stored;
  try {
    const bytes = Uint8Array.from(atob(stored), (c) => c.charCodeAt(0));
    text = new TextDecoder().decode(bytes).replaceAll("\u{FFFD}", "?");
  } catch {
    // Not base64: as stored.
  }
  return text
    .trim()
    .replace(/^success/, () => xl("success"))
    .replace(/^failure/, () => xl("failure"))
    .replace(/ encounter/, () => ` ${xl("encounter")}`);
}
