# Golden responses

Answers recorded from PHP OpenEMR 8.6.0, the oracle for this server.

- `oauth/cases.json`: each request (`name`, `method`, `path`, and a
  `form`, `json` or `raw_json` body, or an `upload` file sent as multipart); `varies` lists JSON pointers whose
  values differ between installs (keys, timestamps) and are replaced by
  `<varies>` on both sides (a segment `*` stands for every array
  element); `auth: "staff"` sends a staff bearer token: an
  administrator's from `golden/token.sh` when recording, the test user's
  (made an administrator) by the password grant when replaying. A path's
  `{uuid:<table>}` (or `{UUID:<table>}`, in capitals) is the uuid of the
  table's first row: from `golden/uuid.sh` when recording, from this
  database when replaying; `{uuid:<table>:<id>}` names the row `id`. The
  rows the cases read beyond a fresh install are `golden/fixtures.sql`,
  loaded by `golden/configure.sh` and by the replay.
- `unordered` lists JSON pointers of arrays whose order OpenEMR does not
  fix (a join with no `ORDER BY`): both sides are sorted before they are
  compared, so their members are still compared exactly.
- `newer` lists JSON pointers of members OpenEMR's source (the
  reference) has that the recorded image, `openemr/openemr:8.6.0`,
  predates, such as `form_encounter.provider_taxonomy`: they are taken
  out of this server's answer before it is compared.
- `later` is the reverse: members the recorded image has that the source
  at the parity commit does not (audit `W-09`), taken out of the recorded
  answer.
- `oauth/<name>.json`: the recorded status, the compared headers and the
  body.
- `oauth/differences.json` and `api/differences.json` list every known difference
  by case (`*` for all), part (`status`, `body` or `header:<name>`),
  the exact normalized Rust value (`expected`), the spec reference and the
  reason. The replay rejects a different value, including an unrelated
  error, and flags case-specific exceptions that now agree with PHP.
  A reference ending in `/<uuid:1>` must retain its full prefix and
  end in a valid, non-nil UUID. Within one response, equal labels must
  identify the same resource and different labels must remain distinct.

To record again: `docker compose -p openemr-golden -f golden/compose.yaml up -d`,
wait for the install, `golden/configure.sh`, then
`OPENEMR_GOLDEN_URL=http://127.0.0.1:58086 cargo test -p openemr-server --test oauth -- --ignored golden_record`.
The replay, `golden_oauth_matches_openemr`, runs with the live tests. It
fails when a case has no recorded answer it can read; so does
`every_golden_case_is_recorded`, which needs no database.
