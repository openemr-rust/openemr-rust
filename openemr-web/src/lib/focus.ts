// Keeping the keyboard's place (UI8.3): a control that goes away when it is
// used takes the focus with it, and the next Tab starts from the top of the
// page. These put the focus where the work goes on.
import { tick } from "svelte";

/** Somewhere to put the focus: an element, its id, or how to find it once the page has changed. */
export type Place = string | HTMLElement | null | undefined | (() => HTMLElement | null | undefined);

/** The context key under which a list offers its heading. */
export const HEADING = Symbol("the list's heading");

function find(place: Place): HTMLElement | null {
  const found = typeof place === "function" ? place() : typeof place === "string" ? document.getElementById(place) : place;
  return found?.isConnected ? found : null;
}

/** Once the page shows what was just set, focuses the first of the places it has, else the page's heading. */
export async function focusOn(...places: Place[]): Promise<void> {
  await tick();
  const target = [...places, () => document.querySelector("h1")].map(find).find((place) => place !== null);
  if (target) {
    // A heading takes the focus only from a script, and stays out of the Tab order.
    if (target.tabIndex < 0) {
      target.tabIndex = -1;
    }
    target.focus();
  }
}

/** As `focusOn`, only when the focus was lost: a person who has moved on is not pulled back. */
export async function refocus(...places: Place[]): Promise<void> {
  await tick();
  if (document.activeElement === null || document.activeElement === document.body) {
    await focusOn(...places);
  }
}
