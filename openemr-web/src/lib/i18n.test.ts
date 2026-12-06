import { describe, expect, it } from "vitest";
import { i18n } from "./i18n.svelte.ts";

describe("i18n", () => {
  it("is English until loaded, then follows the dictionary", async () => {
    expect(i18n.xl("Sign in")).toBe("Sign in");
    expect(i18n.direction).toBe("ltr");
    let asked = "";
    await i18n.load(undefined, (async (url: string) => {
      asked = url;
      return new Response(
        JSON.stringify({
          lang_id: 9,
          direction: "rtl",
          disabled: false,
          safe_apostrophe: true,
          definitions: { "Sign in": "تسجيل الدخول" },
        }),
        { status: 200 },
      );
    }) as unknown as typeof fetch);
    expect(asked).toBe("/auth/translations");
    expect(i18n.xl("Sign in")).toBe("تسجيل الدخول");
    expect(i18n.xl("Password")).toBe("Password");
    expect(i18n.direction).toBe("rtl");
    await i18n.load(undefined, (async () => new Response("", { status: 500 })) as unknown as typeof fetch);
    expect(i18n.xl("Sign in")).toBe("Sign in");
  });
});
