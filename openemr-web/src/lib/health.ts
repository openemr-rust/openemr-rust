/** What the service's readiness probe said (OS1.2). */
export type Readiness = "ready" | "unavailable" | "unreachable";

/** Ask `/_health/ready`. `unreachable` means no answer at all. */
export async function readiness(fetcher: typeof fetch = fetch): Promise<Readiness> {
  try {
    const response = await fetcher("/_health/ready");
    return response.ok ? "ready" : "unavailable";
  } catch {
    return "unreachable";
  }
}
