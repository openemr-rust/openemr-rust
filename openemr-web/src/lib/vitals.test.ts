import { describe, expect, it } from "vitest";
import { latest, latestVitals, readingOf, whenOf } from "./vitals.ts";
import { history, vitalsHistory, vitalsPage } from "./vitals.ts";
import { chartLines, numbersOf, seriesOf, type History } from "./vitals.ts";

const loinc = (code: string, text: string) => ({ text, coding: [{ system: "http://loinc.org", code }] });
const at = "2025-03-04T09:35:00+00:00";
const earlier = "2025-01-02T08:00:00+00:00";

const pressure = (id: string, date: string, high?: number, low?: number) => ({
  id,
  effectiveDateTime: date,
  code: loinc("85354-9", "Blood pressure panel"),
  component: [
    { code: loinc("8480-6", "Systolic"), valueQuantity: high === undefined ? undefined : { value: high, unit: "mm[Hg]" } },
    { code: loinc("8462-4", "Diastolic"), valueQuantity: low === undefined ? undefined : { value: low, unit: "mm[Hg]" } },
  ],
});

describe("readingOf", () => {
  it("writes blood pressure as systolic over diastolic, and others as a quantity", () => {
    expect(readingOf(pressure("p", at, 120, 80))).toBe("120/80 mm[Hg]");
    expect(readingOf(pressure("p", at))).toBe("");
    expect(readingOf(pressure("p", at, 118))).toBe("118/– mm[Hg]");
    expect(readingOf({ id: "h", code: loinc("8867-4", "Heart rate"), valueQuantity: { value: 62, unit: "/min" } })).toBe("62 /min");
    expect(readingOf({ id: "t", code: loinc("8310-5", "Body temperature") })).toBe("");
  });
});

describe("latest", () => {
  it("keeps the newest time's recorded measurements, without the panel", () => {
    const found = latest([
      { id: "panel", effectiveDateTime: at, code: loinc("85353-1", "Vital signs") },
      pressure("p", at, 120, 80),
      { id: "h", effectiveDateTime: at, code: loinc("8867-4", "Heart rate"), valueQuantity: { value: 62, unit: "/min" } },
      { id: "t", effectiveDateTime: at, code: loinc("8310-5", "Body temperature") },
      { id: "old", effectiveDateTime: earlier, code: loinc("8867-4", "Heart rate"), valueQuantity: { value: 90, unit: "/min" } },
    ]);
    expect(found).toEqual([
      { id: "p", date: at, name: "Blood pressure panel", value: "120/80 mm[Hg]" },
      { id: "h", date: at, name: "Heart rate", value: "62 /min" },
    ]);
  });

  it("is empty when nothing was recorded", () => {
    expect(latest([])).toEqual([]);
    expect(latest([{ id: "t", effectiveDateTime: at, code: loinc("8310-5", "Body temperature") }])).toEqual([]);
  });

  it("passes over a newer form that recorded nothing", () => {
    const found = latest([
      { id: "t", effectiveDateTime: at, code: loinc("8310-5", "Body temperature") },
      { id: "old", effectiveDateTime: earlier, code: loinc("8867-4", "Heart rate"), valueQuantity: { value: 90, unit: "/min" } },
    ]);
    expect(found.map((r) => r.id)).toEqual(["old"]);
  });
});

describe("latestVitals", () => {
  it("asks FHIR for the patient's vital signs", async () => {
    let asked = "";
    const fetcher = async (url: RequestInfo | URL) => {
      asked = String(url);
      return new Response(JSON.stringify({ resourceType: "Bundle", entry: [{ resource: pressure("p", at, 118, 76) }] }));
    };
    expect(await latestVitals("9a0e", fetcher)).toEqual({ kind: "done", value: [{ id: "p", date: at, name: "Blood pressure panel", value: "118/76 mm[Hg]" }] });
    const url = new URL(asked, "http://x");
    expect(url.pathname).toBe("/apis/default/fhir/Observation");
    expect([url.searchParams.get("patient"), url.searchParams.get("category")]).toEqual(["9a0e", "vital-signs"]);
    expect((await latestVitals("x", async () => new Response("{}", { status: 403 }))).kind).toBe("forbidden");
  });
});

describe("whenOf", () => {
  it("is the day and the minute", () => {
    expect(whenOf(at)).toBe("2025-03-04 09:35");
  });
});

describe("history (UI8.42)", () => {
  const heart = (id: string, date: string, value: number) => ({ id, effectiveDateTime: date, code: loinc("8867-4", "Heart rate"), valueQuantity: { value, unit: "/min" } });

  it("tabulates each time, newest first, a column for each measurement first met", () => {
    const found = history([
      { id: "panel", effectiveDateTime: earlier, code: loinc("85353-1", "Vital signs") },
      heart("h1", earlier, 90),
      pressure("p2", at, 120, 80),
      heart("h2", at, 62),
      { id: "t2", effectiveDateTime: at, code: loinc("8310-5", "Body temperature") },
    ]);
    expect(found.names).toEqual(["Heart rate", "Blood pressure panel"]);
    expect(found.times).toEqual([
      { date: at, values: { "Blood pressure panel": "120/80 mm[Hg]", "Heart rate": "62 /min" } },
      { date: earlier, values: { "Heart rate": "90 /min" } },
    ]);
  });

  it("has no rows when nothing was recorded", () => {
    expect(history([{ id: "t", effectiveDateTime: at, code: loinc("8310-5", "Body temperature") }])).toEqual({ names: [], times: [] });
  });

  it("is read from FHIR, and has a page by the patient's uuid", async () => {
    const fetcher = async () => new Response(JSON.stringify({ entry: [{ resource: heart("h", at, 70) }] }));
    expect(await vitalsHistory("9a0e", fetcher)).toEqual({ kind: "done", value: { names: ["Heart rate"], times: [{ date: at, values: { "Heart rate": "70 /min" } }] } });
    expect(vitalsPage("9a0e 1")).toBe("/vitals?id=9a0e%201");
  });
});

describe("the graph of one measurement (UI8.43)", () => {
  const table: History = {
    names: ["Blood pressure panel", "Heart rate"],
    times: [
      { date: at, values: { "Blood pressure panel": "120/80 mm[Hg]", "Heart rate": "62 /min" } },
      { date: earlier, values: { "Heart rate": "90 /min" } },
    ],
  };

  it("reads the numbers a value is written with", () => {
    expect(numbersOf("120/80 mm[Hg]")).toEqual([120, 80]);
    expect(numbersOf("98.6 [degF]")).toEqual([98.6]);
    expect(numbersOf("")).toEqual([]);
    // A part not recorded keeps its place, so the other is not taken for it.
    expect(numbersOf("118/– mm[Hg]")).toEqual([118, null]);
    expect(numbersOf("–/80 mm[Hg]")).toEqual([null, 80]);
    expect(numbersOf("–/– mm[Hg]")).toEqual([]);
  });

  it("takes one measurement oldest first, without the times it was not taken", () => {
    expect(seriesOf(table, "Heart rate").points).toEqual([
      { date: earlier, numbers: [90] },
      { date: at, numbers: [62] },
    ]);
    expect(seriesOf(table, "Blood pressure panel").points).toEqual([{ date: at, numbers: [120, 80] }]);
  });

  it("draws a line for each number, the lowest at the bottom and the highest at the top", () => {
    const drawn = chartLines(seriesOf(table, "Heart rate"), 200, 100, 10);
    expect(drawn.lines).toEqual(["10.0,10.0 190.0,90.0"]);
    expect([drawn.low, drawn.high]).toEqual([62, 90]);
    const pressure = chartLines(seriesOf(table, "Blood pressure panel"), 200, 100, 10);
    expect(pressure.lines).toHaveLength(2);
    expect(chartLines({ name: "x", points: [] }, 200, 100, 10).lines).toEqual([]);
    expect(chartLines({ name: "x", points: [] }, 200, 100, 10).dots).toEqual([]);
  });

  it("marks each number with a dot titled with its time and the point's value", () => {
    expect(chartLines(seriesOf(table, "Heart rate"), 200, 100, 10).dots).toEqual([
      { x: 10, y: 10, title: `${whenOf(earlier)}: 90` },
      { x: 190, y: 90, title: `${whenOf(at)}: 62` },
    ]);
    // Blood pressure: two dots at one time, each titled with both numbers.
    const pressure = chartLines(seriesOf(table, "Blood pressure panel"), 200, 100, 10).dots;
    expect(pressure.map((d) => d.title)).toEqual([`${whenOf(at)}: 120/80`, `${whenOf(at)}: 120/80`]);
    expect(pressure.map((d) => d.y)).toEqual([10, 90]);
  });

  it("draws a diastolic recorded alone on the diastolic line, not as a systolic", () => {
    const day = (n: number) => `2025-01-0${n}T00:00:00Z`;
    const name = "Blood pressure panel";
    const readings = history([pressure("a", day(1), 120, 80), pressure("b", day(2), undefined, 80), pressure("c", day(3), 118, 76)]);
    const drawn = chartLines(seriesOf(readings, name), 200, 108, 10);
    // From 76 to 120 in 88 units, two a point: the systolic goes from 120 to 118 with no fall to 80.
    expect(drawn.lines).toEqual(["10.0,10.0 190.0,14.0", "10.0,90.0 100.0,90.0 190.0,98.0"]);
    expect(drawn.dots.map((d) => [d.y, d.title])).toEqual([
      [10, "2025-01-01 00:00: 120/80"],
      [90, "2025-01-01 00:00: 120/80"],
      [90, "2025-01-02 00:00: –/80"],
      [14, "2025-01-03 00:00: 118/76"],
      [98, "2025-01-03 00:00: 118/76"],
    ]);
    expect([drawn.low, drawn.high]).toEqual([76, 120]);
    // With no systolic at all, the first line is empty and the second still the diastolic's.
    const alone = chartLines(seriesOf(history([pressure("b", day(2), undefined, 80)]), name), 200, 108, 10);
    expect(alone.lines).toEqual(["", "100.0,98.0"]);
  });

  it("spaces the points by their dates", () => {
    const three = {
      name: "Heart rate",
      points: [
        { date: "2025-01-01T00:00:00Z", numbers: [60] },
        { date: "2025-01-02T00:00:00Z", numbers: [70] },
        { date: "2025-01-11T00:00:00Z", numbers: [80] },
      ],
    };
    // One day of ten across a 180-wide plot is 18 from the start.
    expect(chartLines(three, 200, 100, 10).lines).toEqual(["10.0,90.0 28.0,50.0 190.0,10.0"]);
    // Times that cannot be read fall back to equal steps.
    const unread = { ...three, points: three.points.map((p) => ({ ...p, date: "?" })) };
    expect(chartLines(unread, 200, 100, 10).lines).toEqual(["10.0,90.0 100.0,50.0 190.0,10.0"]);
  });
});
