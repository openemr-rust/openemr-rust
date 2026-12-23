# Parity fixtures

`scope_parity.json` is what OpenEMR 8.6.0's scope classes make of a set of
scopes, written by `scope_parity.php` with PHP 8.5.13, in the image
`openemr/openemr:8.6.0` (league's traits are stubbed; nothing else is loaded):

    php scope_parity.php <openemr checkout> '<scopes as JSON>' '<groups as JSON>'

with the scopes and groups that are in the JSON file: how each scope is read,
which groups grant it when it is asked for (`grants`), and which contain it when
a request is made (`contains`). `tests/scope_parity.rs` checks the grammar
(`AC4.150`–`AC4.156`) against it.

`consent_parity.json` is what OpenEMR 8.6.0's `ScopeConsentResolver` and
`ScopePermissionParser` make of the consent cases, written by
`consent_parity.php` with the same PHP (league's traits, `ScopeRepository` and
`xl` stubbed). The fifth case has every resource, the sixth malformed scopes:

    php consent_parity.php <openemr checkout> '<cases as JSON>'

with the cases that are in the JSON file (each one's `case`).
`tests/consent_parity.rs` checks `openemr_core::consent` against it.
