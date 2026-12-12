// What the About page shows (UI8.33): the version (AP6.22) and the
// registration (AP6.23).
import { get, type Reply } from "./api.ts";

/** The `version` row (AP6.22). */
export type Version = {
  v_major: number;
  v_minor: number;
  v_patch: number;
  v_realpatch: number;
  v_tag: string;
  v_database: number;
  v_acl: number;
};

/**
 * The version as OpenEMR writes it (`src/Services/SoftwareVersion.php`):
 * major.minor.patch, then the tag, then `.realpatch` when there is one.
 */
export function versionString(v: Pick<Version, "v_major" | "v_minor" | "v_patch" | "v_tag" | "v_realpatch">): string {
  const base = `${v.v_major}.${v.v_minor}.${v.v_patch}`;
  return `${base}${v.v_tag}${v.v_realpatch > 0 ? `.${v.v_realpatch}` : ""}`;
}

export const readVersion = (fetcher: typeof fetch = fetch): Promise<Reply<Version>> => get<Version>("/version", {}, fetcher);

/** The words for the registration's status (AP6.23). */
const REGISTRATION: Record<string, string> = {
  UNREGISTERED: "Not registered",
  REGISTERED: "Registered",
  OPT_OUT: "Opted out",
  UNKNOWN: "Unknown",
};

export async function readRegistration(fetcher: typeof fetch = fetch): Promise<Reply<string>> {
  const reply = await get<{ status: string }>("/product", {}, fetcher);
  return reply.kind === "done" ? { kind: "done", value: REGISTRATION[reply.value.status] ?? reply.value.status } : reply;
}
