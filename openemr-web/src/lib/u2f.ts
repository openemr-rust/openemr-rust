// OpenEMR's U2F keys through WebAuthn (AC4.67). Browsers dropped the U2F
// JavaScript API OpenEMR's pages use; a key registered through it still
// answers navigator.credentials.get with the appid extension.
import type { U2fAssertion, U2fRequest } from "#lib/auth.ts";

export function fromBase64url(value: string): Uint8Array<ArrayBuffer> {
  const base64 = value.replaceAll("-", "+").replaceAll("_", "/");
  const binary = atob(base64 + "=".repeat((4 - (base64.length % 4)) % 4));
  return Uint8Array.from(binary, (c) => c.charCodeAt(0));
}

export function toBase64url(bytes: ArrayBuffer | Uint8Array): string {
  const array = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  let binary = "";
  for (const byte of array) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
}

/** The options for navigator.credentials.get. */
export function requestOptions(request: U2fRequest): CredentialRequestOptions {
  return {
    publicKey: {
      challenge: fromBase64url(request.challenge),
      allowCredentials: request.key_handles.map((handle) => ({ type: "public-key", id: fromBase64url(handle) })),
      extensions: { appid: request.app_id },
      userVerification: "discouraged",
      timeout: 60_000,
    },
  };
}

/** Ask the security key; null when the user cancels or no key answers. */
export async function askSecurityKey(
  request: U2fRequest,
  credentials: Pick<CredentialsContainer, "get"> = navigator.credentials,
): Promise<U2fAssertion | null> {
  let credential: Credential | null;
  try {
    credential = await credentials.get(requestOptions(request));
  } catch {
    return null;
  }
  if (!credential || !("rawId" in credential) || !("response" in credential)) {
    return null;
  }
  const key = credential as PublicKeyCredential;
  const response = key.response as AuthenticatorAssertionResponse;
  return {
    key_handle: toBase64url(key.rawId),
    client_data_json: toBase64url(response.clientDataJSON),
    authenticator_data: toBase64url(response.authenticatorData),
    signature: toBase64url(response.signature),
  };
}
