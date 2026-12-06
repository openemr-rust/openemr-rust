import { ENGLISH, loadDictionary, translator, type Dictionary } from "./translation.ts";

let dictionary: Dictionary = $state(ENGLISH);

/**
 * The page's translations (TR13.11): `xl` answers as OpenEMR's `xl` from
 * the session's dictionary, English until it loads.
 */
export const i18n = {
  /** Translate an English constant. */
  get xl(): (constant: string) => string {
    return translator(dictionary);
  },
  /** `ltr` or `rtl`. */
  get direction(): "ltr" | "rtl" {
    return dictionary.direction;
  },
  /** Load the session's dictionary, or language `lang`'s. */
  async load(lang?: number, fetcher: typeof fetch = fetch): Promise<void> {
    dictionary = await loadDictionary(lang, fetcher);
  },
};
