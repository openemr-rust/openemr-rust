// Typed text that is not saved yet (UI8.46), as OpenEMR's pages mark it with
// `somethingChanged` (`interface/main/tabs/js/tabs_view_model.js`): each form
// is held here while it is on the page, and the person is asked before what
// they typed in it is replaced or left.

type Fields = Record<string, string>;
type Held = { form: string; dirty: () => boolean };
const held = new Set<Held>();

/** Put the question to the person; `true` is to go on without saving. */
export type Ask = (question: string) => boolean;

/** OpenEMR's words (`tabClose`). */
export const QUESTION = "You have unsaved changes. Do you want to proceed without saving?";

/** Whether a form's fields hold anything but what they started with; space around a value does not count. */
export const differs = (now: Fields, start: Fields): boolean =>
  Object.keys(now).some((name) => (now[name] ?? "").trim() !== (start[name] ?? "").trim());

/** Hold a form named `form` while it is on the page; answers what lets it go. */
export function hold(form: string, dirty: () => boolean): () => void {
  const one = { form, dirty };
  held.add(one);
  return () => {
    held.delete(one);
  };
}

/** Whether the form named `form`, or any form when none is named, holds unsaved text. */
export const unsaved = (form?: string): boolean => [...held].some((one) => (form === undefined || one.form === form) && one.dirty());

/** Whether what a form holds may be replaced: it holds nothing unsaved, or the person says so. */
export const mayReplace = (form: string, ask: Ask): boolean => !unsaved(form) || ask(QUESTION);

/** What `guard` reads of SvelteKit's `BeforeNavigate`. */
export type Leaving = {
  type: string;
  from: { url: URL } | null;
  to: { url: URL } | null;
  cancel: () => void;
};

/**
 * Ask before a page with unsaved text is left. Leaving the app itself is
 * cancelled, on which the browser asks in its own words; an address that
 * differs only in its fragment, or not at all, leaves nothing.
 */
export function guard(leaving: Leaving, ask: Ask): void {
  const place = (at: { url: URL } | null): string => (at ? at.url.origin + at.url.pathname + at.url.search : "");
  if (!unsaved() || (leaving.type !== "leave" && place(leaving.to) === place(leaving.from))) {
    return;
  }
  if (leaving.type === "leave" || !ask(QUESTION)) {
    leaving.cancel();
  }
}
