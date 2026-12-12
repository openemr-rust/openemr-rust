// Constants shared by the client-side components. Keep this free of any
// content imports so it stays cheap to ship to the browser.

export const SITE_URL = 'https://openemr-rust.github.io';
export const SITE_NAME = 'OpenEMR Rust';
export const ORGANIZATION = 'https://github.com/openemr-rust';

/** The one repository every page on this site is rendered from. */
export const REPOSITORY = 'https://github.com/openemr-rust/openemr-rust';

/** Themes vendored into static/themes/ by bin/sync-lily.mjs. */
export const THEMES = ['light', 'dark', 'nord', 'dracula', 'emerald', 'night'];

export const THEME_LABELS = {
	light: 'Light',
	dark: 'Dark',
	nord: 'Nord',
	dracula: 'Dracula',
	emerald: 'Emerald',
	night: 'Night'
};
