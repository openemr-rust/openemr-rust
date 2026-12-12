# Translation

Normative. Prefix `TR13` (registered in [`../index.md`](../index.md)).
How OpenEMR 8.6.0 turns an English constant into the user's language, from
`library/translation.inc.php` (`xl`, `xlCleanup`, `xlLanguageId`, the
`xl_*` wrappers, `getLanguageDir`). Code: `openemr_db::translation`.

## Lookup

- **TR13.1** The language is the session's `language_choice` when it is a
  positive integer (or a string of digits naming one), else 1, English.
- **TR13.2** `xl(constant)`: newlines in the constant become spaces and
  carriage returns are dropped; then the definition whose `lang_definitions`
  row has that language and whose `lang_constants.constant_name` equals the
  constant exactly (the column is `BINARY` in MySQL, so case and trailing
  spaces count) is the result. With no such row, or an empty definition,
  the constant itself is. Either is then cleaned up (`TR13.3`). With the
  global `disable_translation` true (`AC4.72`'s reading of booleans), no
  lookup is made: the constant is only cleaned up. **Differs from
  OpenEMR:** with several definitions for one constant and language,
  OpenEMR takes whichever MySQL returns first; here it is the lowest
  `def_id`. OpenEMR's per-request cache and APCu preload change nothing
  but speed and are not reproduced; nor is `temp_skip_translations`, a
  flag OpenEMR sets in code, not in `globals`.
- **TR13.3** Cleaning up applies, in order: newlines to spaces, carriage
  returns removed, `"` and `'` to a backtick (left alone when the global
  `translate_no_safe_apostrophe` is true), and everything from the first
  `{{` to the last `}}` after it removed (the context marker). The result
  MUST equal PHP's `preg_replace` with OpenEMR's patterns.
- **TR13.4** `xl_list_label`, `xl_layout_label`, `xl_gacl_group`,
  `xl_form_title`, `xl_document_category`, and `xl_appt_category` call
  `xl` when their global (`translate_lists`, `translate_layout`,
  `translate_gacl_groups`, `translate_form_titles`,
  `translate_document_categories`, `translate_appt_categories`; each true
  by default) is true, and otherwise return the constant unchanged, not
  cleaned up.
- **TR13.5** A language's direction is `rtl` when its `lang_languages`
  row has `lang_is_rtl` set, and `ltr` otherwise, also when there is no
  row; language 0 is read as 1.

## Serving

- **TR13.6** `GET /auth/translations?lang=N` answers the language's
  dictionary as JSON: `lang_id` (`TR13.1`, 1 when `lang` is absent or not
  positive), `direction` (`TR13.5`), `disabled` and `safe_apostrophe`
  (the two globals), and `definitions`, each constant with a non-empty
  definition mapped to what `xl` answers for it (the lowest `def_id`,
  cleaned up); none when disabled. A `lang` that is not an integer is a
  `400` problem document. No session is needed: OpenEMR ships the
  translations openly, and the sign-in page needs them.
- **TR13.7** The web client's `translator` answers a constant as `xl`
  does from a dictionary: newlines made spaces and carriage returns
  dropped, then its definition, else the constant cleaned up (`TR13.3`,
  the same PHP table). A dictionary that cannot be loaded is English with
  nothing translated.

## The sign-in language

- **TR13.8** The default language (`getDefaultLanguage`) is the
  `lang_languages` row whose description equals the global
  `language_default` (default `English (Standard)`) when exactly one row
  does; otherwise id 1, named `English`. (The seeded English row is named
  `English`, so a new site falls back.)
- **TR13.9** The sign-in menu (`getLanguagesList`, `displayLanguage`),
  served by `GET /auth/languages?lang=N` (`lang` as in `TR13.6`, the
  session's choice when absent): every language, labelled with its
  description's definition in language `N` when that is non-empty, else
  its description, ordered by that label, then id. The `dummy` language
  is left out unless the global `allow_debug_language` (default true) is
  true. Unless `language_menu_showall` (default true) is true, only
  languages whose description is one of the `language_menu_other` rows
  are offered. The menu is shown when (more than one `language_menu_other`
  row exists, or `language_menu_showall` is true) and the list does not
  hold exactly one language. The labels are ordered under `openemr_ci`
  (`SC2.23`), ignoring case and accents as MySQL does.
  With several definitions of one description, OpenEMR lists the language
  once per definition; here too, as the join is the same.
- **TR13.10** A sign-in names its language (`languageChoice`, JSON
  `language`, a number or a string). The session keeps it before the
  password is checked, whatever the outcome, as OpenEMR does: an absent,
  empty, or `"0"` value is 1 (PHP `empty()`), and the value is then read
  as `TR13.1` reads the session's (digits only and positive, else 1). It is
  not checked against the menu, as in OpenEMR. `/auth/login`, `/auth/mfa`,
  and `/auth/session` answer it as `lang_id`, and `/auth/translations`
  without `lang` serves it. The web sign-in page shows the menu when
  `TR13.9` says so, its first entry `Default - <name>`, and otherwise
  sends the default, as OpenEMR's hidden field does.

## Pages

- **TR13.11** The web pages load the session's dictionary (`TR13.10`) when
  they open, after a sign-in, and after a sign-out, and show their English
  text through `translator` (`TR13.7`); the document's `dir` follows the
  dictionary's direction. Until it loads, the pages are English and left to
  right. Every page is: sign-in (with the second-factor
  steps), home, password change, and second factors; messages from the
  service are passed through `xl` too, as OpenEMR passes them.
- **TR13.12** A user's own `global:language_default` (`user_settings`)
  does not change the session's language: the sign-in's choice decides
  (`TR13.10`), 1 when none is named. In OpenEMR every sign-in sets the
  session's `language_choice` (`library/auth.inc.php`, 1 when empty), and
  `xlLanguageId` (`library/translation.inc.php`) reads only that; the
  user's settings replace the globals only after sign-in
  (`interface/globals.php`), where `language_default` is read for the
  direction when the session has no choice, which a signed-in session
  always has. The sign-in menu's default (`TR13.8`) is the site's, as no
  user is known yet.

The Lily components the pages use (`Button`, `ErrorMessage`, `Field`,
`Form`, `PasswordInput`, `Select`, `TextInput`, `SuccessPanel`,
`QrCodeImage`, `Header`, `SkipLink`, at 0.13.1) show no text of their own:
every label is a property the page passes through `xl`. `Field` adds only
a `*` hidden from assistive technology. A component added later that
brings its own words needs checking again.

## Not yet specified

- A user's own language setting, which OpenEMR's `user_settings` may
  hold over the globals.

## Evidence

| Id | Test |
| --- | --- |
| TR13.1 | `openemr-db` `translation::tests::the_language_choice_falls_back_to_english` |
| TR13.2, TR13.4, TR13.5 | `openemr-db` live `tests/translation.rs` `constants_are_translated_as_openemr_translates_them` (lowest `def_id`, exact match, empty definition, other language, newlines before the lookup, cleaned definition, disabled engine, wrappers and their globals, direction) |
| TR13.3 | `openemr-db` `tests/translation.rs` `cleanup_matches_php`: 14 strings against PHP 8.6.0's `preg_replace` with both pattern lists (`fixtures/xl-cleanup-golden.php`, 2026-12-06) |
| TR13.6 | `openemr-server` live `tests/translation.rs` (two languages committed and removed: lowest `def_id`, cleaned definition, empty left out, direction, absent and non-positive `lang` read as 1, `lang=de` a `400`) |
| TR13.7 | `openemr-web` `translation.test.ts` (the PHP cleanup table, the translator, loading and its fallbacks); `pnpm check` |
| TR13.8, TR13.9 | `openemr-db` live `the_sign_in_menu_is_offered_as_openemr_offers_it` (fallback default, a matching default, the dummy language, translated labels and their order, the allowed list, one language and no menu); `openemr-server` live `tests/translation.rs` (`/auth/languages`) |
| TR13.10 | `openemr-db` `translation::tests::a_sign_in_names_its_language_as_openemr_reads_it`; `openemr-server` live `tests/translation.rs` (a string and a number kept in the session and answered by `/auth/login`, `/auth/session`, and `/auth/translations`; absent, empty, `0`, non-digits, and null read as 1); `openemr-web` `auth.test.ts` ("names the language chosen"), `translation.test.ts` (`loadLoginLanguages`), `pnpm check` |
| TR13.11 | `openemr-web` `i18n.test.ts` (English until loaded, the session's dictionary, direction, back to English on failure); `e2e/translation.spec.ts` against `openemr-server` and PostgreSQL 19: a right-to-left language made for the test, chosen from the menu, translates the home, password, and second-factor pages and sets `dir="rtl"`, and signing out returns to English, left to right (2026-12-06) |
| TR13.12 | `openemr-server` live `tests/translation.rs` (a user whose `global:language_default` names another language signs in with none named and gets English) |
