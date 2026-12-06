/** A language's translations, as `/auth/translations` serves them (TR13.6). */
export type Dictionary = {
  lang_id: number;
  direction: "ltr" | "rtl";
  disabled: boolean;
  safe_apostrophe: boolean;
  /** Each constant with a definition, mapped to what `xl` answers. */
  definitions: Record<string, string>;
};

/** English with nothing translated: what to use until a dictionary loads. */
export const ENGLISH: Dictionary = {
  lang_id: 1,
  direction: "ltr",
  disabled: false,
  safe_apostrophe: true,
  definitions: {},
};

/**
 * OpenEMR's `xlCleanup` (TR13.3): newlines to spaces, carriage returns
 * removed, quote marks to a backtick when `safe`, and everything from the
 * first `{{` to the last `}}` after it removed.
 */
export function cleanup(text: string, safe: boolean): string {
  let out = text.replaceAll("\n", " ").replaceAll("\r", "");
  if (safe) {
    out = out.replaceAll('"', "`").replaceAll("'", "`");
  }
  const start = out.indexOf("{{");
  const end = out.lastIndexOf("}}");
  if (start >= 0 && end >= start + 2) {
    out = out.slice(0, start) + out.slice(end + 2);
  }
  return out;
}

/**
 * OpenEMR's `xl` (TR13.2) over a dictionary: the definition of the
 * constant (newlines made spaces, carriage returns dropped), else the
 * constant cleaned up.
 */
export function translator(dictionary: Dictionary): (constant: string) => string {
  return (constant) => {
    const key = constant.replaceAll("\n", " ").replaceAll("\r", "");
    const found = dictionary.disabled ? undefined : dictionary.definitions[key];
    return found ?? cleanup(key, dictionary.safe_apostrophe);
  };
}

/**
 * Load a language's dictionary, the session's when `lang` is not given
 * (TR13.10); English with nothing translated on failure.
 */
export async function loadDictionary(
  lang?: number,
  fetcher: typeof fetch = fetch,
): Promise<Dictionary> {
  const query = lang === undefined ? "" : `?lang=${encodeURIComponent(String(lang))}`;
  try {
    const response = await fetcher(`/auth/translations${query}`, {
      credentials: "same-origin",
    });
    return response.ok ? ((await response.json()) as Dictionary) : ENGLISH;
  } catch {
    return ENGLISH;
  }
}

/** A language offered at sign-in (TR13.8). */
export type Offered = { lang_id: number; label: string; description: string };

/** The sign-in page's language choice (TR13.8, TR13.9). */
export type LoginLanguages = {
  default_id: number;
  default_name: string;
  show_menu: boolean;
  languages: Offered[];
};

/** The sign-in page's languages, or `null` when they cannot be loaded. */
export async function loadLoginLanguages(fetcher: typeof fetch = fetch): Promise<LoginLanguages | null> {
  try {
    const response = await fetcher("/auth/languages", { credentials: "same-origin" });
    return response.ok ? ((await response.json()) as LoginLanguages) : null;
  } catch {
    return null;
  }
}
