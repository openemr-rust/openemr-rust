import { afterEach, describe, expect, it } from "vitest";
import { differs, guard, hold, mayReplace, QUESTION, unsaved } from "./unsaved.ts";

const releases: (() => void)[] = [];
const holding = (form: string, dirty: boolean) => releases.push(hold(form, () => dirty));
afterEach(() => releases.splice(0).forEach((free) => free()));

/** A person who answers `answer`, and what they were asked. */
const person = (answer: boolean) => {
  const asked: string[] = [];
  return { asked, ask: (question: string) => (asked.push(question), answer) };
};

describe("differs (UI8.46)", () => {
  it("is so when a field holds other than it started with, but for space around it", () => {
    expect(differs({ plan: "" }, { plan: "" })).toBe(false);
    expect(differs({ plan: " Rest \n" }, { plan: "Rest" })).toBe(false);
    expect(differs({ plan: "Rest" }, { plan: "" })).toBe(true);
    expect(differs({ plan: "" }, { plan: "Rest" })).toBe(true);
  });
});

describe("mayReplace (UI8.46)", () => {
  it("asks only when that form holds unsaved text, and takes the answer", () => {
    const [yes, no] = [person(true), person(false)];
    expect(mayReplace("note", no.ask)).toBe(true);
    holding("vitals", true);
    holding("note", false);
    expect(mayReplace("note", no.ask)).toBe(true);
    expect(no.asked).toEqual([]);
    expect(mayReplace("vitals", no.ask)).toBe(false);
    expect(mayReplace("vitals", yes.ask)).toBe(true);
    expect([...no.asked, ...yes.asked]).toEqual([QUESTION, QUESTION]);
  });

  it("forgets a form that has gone from the page", () => {
    const free = hold("note", () => true);
    expect([unsaved(), unsaved("note"), unsaved("vitals")]).toEqual([true, true, false]);
    free();
    expect(unsaved()).toBe(false);
  });
});

describe("guard (UI8.46)", () => {
  const at = (path: string) => ({ url: new URL(path, "http://localhost") });
  /** Whether leaving is cancelled when the person answers `answer`, and how often they are asked. */
  const leave = (type: string, from: string, to: string | null, answer: boolean) => {
    const { asked, ask } = person(answer);
    let cancelled = false;
    guard({ type, from: at(from), to: to === null ? null : at(to), cancel: () => (cancelled = true) }, ask);
    return [cancelled, asked.length];
  };

  it("lets a page with nothing unsaved go", () => {
    holding("note", false);
    expect(leave("link", "/encounter", "/patients", false)).toEqual([false, 0]);
    expect(leave("leave", "/encounter", null, false)).toEqual([false, 0]);
  });

  it("asks before unsaved text is left, for another page or another patient on this one", () => {
    holding("patient", true);
    expect(leave("link", "/new-patient?id=a", "/patients", false)).toEqual([true, 1]);
    expect(leave("link", "/new-patient?id=a", "/new-patient", false)).toEqual([true, 1]);
    expect(leave("goto", "/new-patient?id=a", "/patients", true)).toEqual([false, 1]);
  });

  it("leaves the browser to ask when the app itself is left", () => {
    holding("note", true);
    expect(leave("leave", "/encounter", null, true)).toEqual([true, 0]);
  });

  it("does not ask when the place is the same", () => {
    holding("note", true);
    expect(leave("link", "/encounter?eid=1", "/encounter?eid=1", false)).toEqual([false, 0]);
    expect(leave("popstate", "/encounter?eid=1", "/encounter?eid=1#main", false)).toEqual([false, 0]);
  });
});
