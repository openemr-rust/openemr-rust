import { describe, expect, it } from "vitest";
import { ENGLISH, cleanup, loadDictionary, loadLoginLanguages, translator, type Dictionary } from "./translation";

/** Input, PHP's output with safe apostrophes, without (the same table as
 * openemr-db's tests/translation.rs, made by PHP 8.6.0's preg_replace). */
const GOLDEN: [string, string, string][] = [
  ["Don't \"say\"", "Don`t `say`", "Don't \"say\""],
  ["a\r\nb", "a b", "a b"],
  ["Open{{verb}} it {{x}}!", "Open!", "Open!"],
  ["x }} y {{", "x }} y {{", "x }} y {{"],
  ["{{}}", "", ""],
  ["{{a\nb}}c", "c", "c"],
  ["{{{x}}}", "", ""],
  ["a{{b}}}c", "ac", "ac"],
  ["é{{ü}}ß'", "éß`", "éß'"],
  ["{{}", "{{}", "{{}"],
  ["}}{{", "}}{{", "}}{{"],
  ["a{}}{{", "a{}}{{", "a{}}{{"],
  ["\"{{'}}\"", "``", "\"\""],
  ["plain", "plain", "plain"],
];

describe("cleanup", () => {
  it("matches PHP", () => {
    for (const [input, safe, unsafe] of GOLDEN) {
      expect(cleanup(input, true), input).toBe(safe);
      expect(cleanup(input, false), input).toBe(unsafe);
    }
  });
});

const dictionary: Dictionary = {
  lang_id: 7,
  direction: "rtl",
  disabled: false,
  safe_apostrophe: true,
  definitions: { Save: "Sichern", "Two words": "Zwei Wörter" },
};

describe("translator", () => {
  it("answers as xl does", () => {
    const xl = translator(dictionary);
    expect(xl("Save")).toBe("Sichern");
    expect(xl("save")).toBe("save");
    expect(xl("Two\r\nwords")).toBe("Zwei Wörter");
    expect(xl("Don't{{verb}}")).toBe("Don`t");
    expect(translator({ ...dictionary, safe_apostrophe: false })("Don't")).toBe("Don't");
    expect(translator({ ...dictionary, disabled: true })("Save")).toBe("Save");
  });
});

describe("loadDictionary", () => {
  it("asks for the language and falls back to English", async () => {
    let asked = "";
    const ok = (async (url: string) => {
      asked = url;
      return new Response(JSON.stringify(dictionary), { status: 200 });
    }) as unknown as typeof fetch;
    expect(await loadDictionary(7, ok)).toEqual(dictionary);
    expect(asked).toBe("/auth/translations?lang=7");
    const bad = (async () => new Response("{}", { status: 400 })) as unknown as typeof fetch;
    expect(await loadDictionary(7, bad)).toBe(ENGLISH);
    const down = (async () => {
      throw new TypeError("offline");
    }) as unknown as typeof fetch;
    expect(await loadDictionary(7, down)).toBe(ENGLISH);
  });
});

describe("loadLoginLanguages", () => {
  it("loads the menu, or nothing", async () => {
    const menu = { default_id: 1, default_name: "English", show_menu: true, languages: [{ lang_id: 2, label: "Svenska", description: "Swedish" }] };
    let asked = "";
    const ok = (async (url: string) => {
      asked = url;
      return new Response(JSON.stringify(menu), { status: 200 });
    }) as unknown as typeof fetch;
    expect(await loadLoginLanguages(ok)).toEqual(menu);
    expect(asked).toBe("/auth/languages");
    const down = (async () => {
      throw new TypeError("offline");
    }) as unknown as typeof fetch;
    expect(await loadLoginLanguages(down)).toBeNull();
  });
});
