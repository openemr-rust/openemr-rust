import { describe, expect, it } from "vitest";
import { askSecurityKey, fromBase64url, requestOptions, toBase64url } from "#lib/u2f.ts";

const request = { challenge: "AAEC_-8", app_id: "https://emr.example.test", key_handles: ["a2V5LzE"] };

describe("security keys (AC4.67)", () => {
  it("round-trips base64url without padding", () => {
    expect(Array.from(fromBase64url("AAEC_-8"))).toEqual([0, 1, 2, 255, 239]);
    expect(toBase64url(new Uint8Array([0, 1, 2, 255, 239]))).toBe("AAEC_-8");
  });

  it("asks for the registered keys with OpenEMR's app id", () => {
    const options = requestOptions(request).publicKey!;
    expect(options.extensions).toEqual({ appid: "https://emr.example.test" });
    expect(options.allowCredentials?.map((c) => toBase64url(c.id as Uint8Array))).toEqual(["a2V5LzE"]);
    expect(toBase64url(options.challenge as Uint8Array)).toBe("AAEC_-8");
  });

  it("returns the answer's fields as base64url, or null when cancelled", async () => {
    const bytes = (n: number) => new Uint8Array([n, n]).buffer;
    const credential = {
      rawId: bytes(1),
      response: { clientDataJSON: bytes(2), authenticatorData: bytes(3), signature: bytes(4) },
    } as unknown as Credential;
    expect(await askSecurityKey(request, { get: async () => credential })).toEqual({
      key_handle: "AQE",
      client_data_json: "AgI",
      authenticator_data: "AwM",
      signature: "BAQ",
    });
    expect(
      await askSecurityKey(request, {
        get: async () => {
          throw new DOMException("cancelled", "NotAllowedError");
        },
      }),
    ).toBeNull();
  });
});
