// The browser tests' own user (AC4.66), made and removed through psql so
// the tests need no database driver. They commit, as the server's live tests
// do, so everything they make is removed again.
import { execFileSync } from "node:child_process";

export const USERNAME = "e2e_pat";
export const PASSWORD = "Start-pass-7!";
export const NEW_PASSWORD = "Changed-pass-8!";

// PHP password_hash(PASSWORD, PASSWORD_BCRYPT), as OpenEMR stores it.
const HASH = "$2y$12$WVUAo1h8wgqAPNYrWpsV7.m0WWu7Fd6IvqFI9ccf0duZwi78EV9jS";

const CLEANUP_KEYS = `
DELETE FROM keys WHERE name IN ('sevena', 'sevenb');
`;

const CLEANUP = `
DELETE FROM login_mfa_registrations WHERE user_id = 9701;
DELETE FROM users_secure WHERE id = 9701;
DELETE FROM users WHERE id = 9701;
DELETE FROM groups WHERE "user" = '${USERNAME}';
DELETE FROM gacl_groups_aro_map WHERE aro_id = 9701;
DELETE FROM gacl_aro WHERE id = 9701;
DELETE FROM ip_tracking WHERE ip_string IN ('::1', '127.0.0.1');
`;

const FIXTURE = `
INSERT INTO users (id, username, active) VALUES (9701, '${USERNAME}', 1);
INSERT INTO groups (name, "user") VALUES ('Default', '${USERNAME}');
INSERT INTO gacl_aro (id, section_value, value, name) VALUES (9701, 'users', '${USERNAME}', 'Pat');
INSERT INTO gacl_groups_aro_map (group_id, aro_id) VALUES (13, 9701);
INSERT INTO users_secure (id, username, password, last_update_password)
  VALUES (9701, '${USERNAME}', '${HASH}', LOCALTIMESTAMP(0));
`;

export function databaseUrl(): string {
  const url = process.env.OPENEMR_TEST_DATABASE_URL;
  if (!url) {
    throw new Error("The browser tests need OPENEMR_TEST_DATABASE_URL");
  }
  return url;
}

export function psql(sql: string): void {
  execFileSync("psql", [databaseUrl(), "-v", "ON_ERROR_STOP=1", "-q", "-c", sql], { stdio: "pipe" });
}

/**
 * The site's keys are made on first use and held by the running server, so
 * no test removes them in the middle of the run (the server could no longer
 * read what it encrypted); the run's setup and teardown do.
 */
export function removeKeys(): void {
  psql(CLEANUP_KEYS);
}

export function makeUser(): void {
  psql(CLEANUP + FIXTURE);
}

export function removeUser(): void {
  psql(CLEANUP);
}

const LANGUAGE_CLEANUP = `
DELETE FROM lang_definitions WHERE def_id BETWEEN 9711 AND 9719;
DELETE FROM lang_constants WHERE cons_id BETWEEN 9711 AND 9719;
DELETE FROM lang_languages WHERE lang_id = 9711;
`;

/** A right-to-left language, Testic, translating a few of the pages' constants. */
export function makeLanguage(): void {
  psql(
    LANGUAGE_CLEANUP +
      `
INSERT INTO lang_languages (lang_id, lang_code, lang_description, lang_is_rtl) VALUES (9711, 'tq', 'Testic', 1);
INSERT INTO lang_constants (cons_id, constant_name) VALUES (9711, 'Sign in'), (9712, 'Signed in as'), (9713, 'Change password'), (9714, 'Multi-factor authentication');
INSERT INTO lang_definitions (def_id, cons_id, lang_id, definition) VALUES (9711, 9711, 9711, 'Enter'), (9712, 9712, 9711, 'Entered as'), (9713, 9713, 9711, 'Alter password'), (9714, 9714, 9711, 'Second factors');
`,
  );
}

export function removeLanguage(): void {
  psql(LANGUAGE_CLEANUP);
}
