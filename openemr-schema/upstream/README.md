# Upstream

`database.sql` is OpenEMR's `sql/database.sql`, unchanged, from
`openemr/openemr` at `72d558eea0030be8a82012ab39d5db72ae45c5ab`
(OpenEMR 8.6.0, `$v_database` 589), copied 2026-12-05. It is GPL-3.0,
like this repository. Replace it only together with a parity-target change
(`W0.9`).

`Installer.class.php` is OpenEMR's `library/classes/Installer.class.php` at
the same commit, unchanged. `openemr-schema --acl` reads the phpGACL calls
in its `install_gacl` method to generate the default access control lists
(`AC4.8`). Like `database.sql`, it is GPL-3.0 code from OpenEMR.

`_rest_routes_fhir_r4_us_core_3_1_0.inc.php` is OpenEMR's
`apis/routes/_rest_routes_fhir_r4_us_core_3_1_0.inc.php` at the same commit,
unchanged, copied 2026-12-07. `tests/fhir_routes.rs` checks the route table
of `spec/fhir/index.md` (`FH7.1`) against it. It is GPL-3.0 code from
OpenEMR.

`_rest_routes_standard.inc.php` is OpenEMR's
`apis/routes/_rest_routes_standard.inc.php` at the same commit, unchanged,
copied 2026-12-06. `tests/api_routes.rs` checks the route table of
`spec/api/index.md` (`AP6.9`) against it. It is GPL-3.0 code from OpenEMR.

`example_patient_data.sql` is OpenEMR's `sql/example_patient_data.sql` at
the same commit, unchanged, copied 2026-12-06: fourteen made-up patients.
`openemr-migrate/tests/fixture_import.rs` loads it after `database.sql`
into MySQL or MariaDB and imports the result (`MG3`). It is GPL-3.0 data
from OpenEMR.

`menus/` holds OpenEMR's menus, `interface/main/tabs/menu/menus/*.json` and
(as `patient.json`) its `patient_menus/standard.json`, at the same commit,
unchanged, copied 2026-12-24. `tests/menus.rs` checks the inventory of
`spec/ui/index.md` (`UI8.1`) against them. They are GPL-3.0 code from
OpenEMR.

`ServerScopeListEntity.php` is OpenEMR's
`src/Common/Auth/OpenIDConnect/Entities/ServerScopeListEntity.php` at the
same commit, unchanged, copied 2026-12-06. `openemr-core/tests/oauth_scopes.rs`
checks the server's scope list (`AC4.157`) against it. It is GPL-3.0 code
from OpenEMR.
