# Parity fixtures

`scope_parity.json` is what OpenEMR 8.6.0's scope classes make of a set of
scopes, written by `scope_parity.php` with PHP 8.6 (league's traits are
stubbed; nothing else is loaded):

    php scope_parity.php <openemr checkout> '<scopes as JSON>' '<groups as JSON>'

with the scopes and groups that are in the JSON file. `tests/scope_parity.rs`
checks the grammar (`AC4.150`–`AC4.156`) against it.
