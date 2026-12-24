// The app reads and writes only through what the specification names (UI8.2),
// and writes no colour of its own (UI8.4): read from the app's own source.
import { describe, expect, it } from "vitest";
import api from "../../../spec/api/index.md?raw";
import fhir from "../../../spec/fhir/index.md?raw";

const specs = Object.values(import.meta.glob<string>("../../../spec/**/*.md", { query: "?raw", import: "default", eager: true })).join("\n");
const sources = Object.entries({
  ...import.meta.glob<string>("./**/*.{ts,svelte}", { query: "?raw", import: "default", eager: true }),
  ...import.meta.glob<string>("../routes/**/*.{ts,svelte}", { query: "?raw", import: "default", eager: true }),
}).filter(([name]) => !name.endsWith(".test.ts"));
const pages = Object.keys(import.meta.glob("../routes/**/+page.svelte")).map(
  (name) => name.replace("../routes", "").replace(/\/\+page\.svelte$/, "") || "/",
);

/** The routes of a specification's table: "GET /patient/:puuid", with the path's names left out. */
const routesOf = (text: string, base: string): string[] =>
  [...text.matchAll(/^\| \d+ \| `(\w+)` \| `([^`]+)`/gm)].map(
    ([, method = "", path = ""]) => `${method} ${path.replace(base, "").replace(/:\w+/g, ":")}`,
  );

/** The text without its comments, so that a route only spoken of is not one called. */
const code = (text: string): string => text.replace(/\/\*[\s\S]*?\*\/|<!--[\s\S]*?-->|^\s*\/\/.*$/gm, "");

/** Every address written in the text, each value put into it as ":". */
function addresses(text: string): { address: string; before: string }[] {
  const found: { address: string; before: string }[] = [];
  for (const start of text.matchAll(/(["`])(?=(?:\$\{(?:BASE|FHIR|base)\})?\/[A-Za-z_])/g)) {
    const quote = start[1];
    let [address, depth, at] = ["", 0, start.index + 1];
    for (; at < text.length && (depth > 0 || text[at] !== quote); at++) {
      if (text.startsWith("${", at)) {
        address += depth === 0 ? ":" : "";
        depth += 1;
        at += 1;
      } else if (depth > 0) {
        depth += text[at] === "{" ? 1 : text[at] === "}" ? -1 : 0;
      } else {
        address += text[at];
      }
    }
    found.push({ address, before: text.slice(Math.max(0, start.index - 60), start.index) });
  }
  return found;
}

const segments = (path: string): string[] => path.split("/").slice(1);
/**
 * Whether a call fits a route; a value may stand for a word of the path too
 * (`${kind}`), and a name written with capitals for a value (`_ActEncounterCode`).
 */
const fits = (call: string, route: string): boolean => {
  const [a, b] = [segments(call), segments(route)];
  return a.length === b.length && a.every((part, i) => part === b[i] || part === ":" || (b[i] === ":" && /[A-Z]/.test(part)));
};

describe("the app's addresses", () => {
  const standard = routesOf(api, "/api");
  const resources = routesOf(fhir, "/fhir");

  it("reads both route tables", () => {
    expect(standard).toContain("GET /patient/:/encounter");
    expect(standard.length).toBeGreaterThan(100);
    expect(resources).toContain("GET /Observation");
    expect(resources.length).toBeGreaterThan(100);
  });

  it("are routes the specification names, or the app's own pages (UI8.2)", () => {
    const unnamed: string[] = [];
    let calls = 0;
    for (const [name, text] of sources) {
      for (const { address, before } of addresses(code(text))) {
        const path = (address.split(/[?#]/)[0] ?? "").replace(/(?<!\/):$/, "");
        const method = /send\(\s*"(\w+)",\s*$/.exec(before)?.[1];
        const read = /\b(?:get|getOne|getList)(?:<.*>)?\(\s*$/.test(before) ? "GET" : undefined;
        const verb = method ?? read;
        if (verb) {
          calls += 1;
          if (![...standard, ...resources].some((route) => route.startsWith(`${verb} `) && fits(path, route.slice(verb.length + 1)))) {
            unnamed.push(`${name}: ${verb} ${path}`);
          }
          continue;
        }
        const built = [...standard, ...resources].some((route) => fits(path, route.slice(route.indexOf(" ") + 1)));
        // The specification writes the site as `<site>`, and leaves `/oauth2/<site>/` out.
        const fixed = path.replace(/\/:.*$/, "").replace("/apis/default/", "/apis/<site>/");
        const named = fixed.startsWith("/oauth2/default/")
          ? new RegExp(`[ \`/]${fixed.replace("/oauth2/default/", "")}[ \`]`).test(specs)
          : specs.includes(fixed);
        if (!pages.includes(path) && !built && !named) {
          unnamed.push(`${name}: ${path}`);
        }
      }
    }
    expect(calls).toBeGreaterThan(25);
    expect(unnamed).toEqual([]);
  });

  it("are called only from src/lib (UI8.2)", () => {
    const callers = sources.filter(([, text]) => /\bfetch\(|XMLHttpRequest|sendBeacon|WebSocket|EventSource/.test(code(text))).map(([name]) => name);
    expect(callers.filter((name) => !/^\.\/\w+\.ts$/.test(name))).toEqual([]);
  });
});

describe("the app's colours", () => {
  it("come from Lily's tokens (UI8.4)", () => {
    const own = sources.filter(([, text]) => /#[0-9a-fA-F]{3,8}\b(?=["';\s])|\b(?:rgb|hsl|oklch)a?\(|\bcolor:\s*[a-z]/.test(code(text))).map(([name]) => name);
    expect(own).toEqual([]);
  });
});
