<?php
// Reads [{"password", "hash", "globals"}] as JSON on standard input and prints,
// for each, whether OpenEMR's AuthHash verifies the password and whether it
// would rehash (AC4.24: hashes made by openemr-auth work in PHP OpenEMR).
require __DIR__ . '/authhash.php';

$out = [];
foreach (json_decode(stream_get_contents(STDIN), true) as $case) {
    $out[] = ['valid' => verify($case['password'], $case['hash']), 'needs_rehash' => needs_rehash($case['globals'], $case['hash'])];
}
echo json_encode($out), "\n";
