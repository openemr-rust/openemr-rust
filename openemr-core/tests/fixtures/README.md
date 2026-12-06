# Parity fixtures

`scope_parity.json` is what OpenEMR 8.6.0's scope classes make of a set of
scopes, written by `scope_parity.php` with PHP 8.6 (league's traits are
stubbed; nothing else is loaded):

    php scope_parity.php <openemr checkout> '<scopes as JSON>' '<groups as JSON>'

with the scopes and groups that are in the JSON file. `tests/scope_parity.rs`
checks the grammar (`AC4.150`–`AC4.156`) against it.

`consent_parity.json` is what OpenEMR 8.6.0's `ScopeConsentResolver` and
`ScopePermissionParser` make of four consent cases, written by
`consent_parity.php` with PHP 8.6 (league's traits, `ScopeRepository` and
`xl` stubbed):

    php consent_parity.php <openemr checkout> '<cases as JSON>'

with the cases that are in the JSON file (each one's `case`).
`tests/consent_parity.rs` checks `openemr_core::consent` against it.
