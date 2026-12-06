<?php
// Test vectors for openemr-auth (AC4.20-AC4.24), made by PHP itself.
//
//   php openemr-auth/tests/vectors.php > openemr-auth/tests/vectors.json
//
// verify() and needs_rehash() are in authhash.php.

require __DIR__ . '/authhash.php';

function salt16(): string
{
    $alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    $s = '';
    for ($i = 0; $i < 16; $i++) {
        $s .= $alphabet[random_int(0, 61)];
    }
    return $s;
}

$passwords = ['correct horse battery staple', "p\u{e4}ssw\u{f6}rd \u{2713}", str_repeat('a', 72) . 'TAIL', '0'];
$hashes = [];
foreach ($passwords as $p) {
    foreach ([4, 10, 12] as $cost) {
        $h = password_hash($p, PASSWORD_BCRYPT, ['cost' => $cost]);
        $hashes[] = [$p, $h];
        $hashes[] = [$p, '$2a$' . substr($h, 4)];
        $hashes[] = [$p, '$2b$' . substr($h, 4)];
    }
    $hashes[] = [$p, password_hash($p, PASSWORD_ARGON2I, ['memory_cost' => 1024, 'time_cost' => 1, 'threads' => 1])];
    $hashes[] = [$p, password_hash($p, PASSWORD_ARGON2ID, ['memory_cost' => 1024, 'time_cost' => 2, 'threads' => 1])];
    $hashes[] = [$p, password_hash($p, PASSWORD_ARGON2ID)];
    foreach ([1000, 5000] as $rounds) {
        $hashes[] = [$p, crypt($p, '$6$rounds=' . $rounds . '$' . salt16() . '$')];
    }
    $hashes[] = [$p, crypt($p, '$6$' . salt16() . '$')];
}
$hashes[] = ['correct horse battery staple', crypt('correct horse battery staple', '$6$rounds=100000$' . salt16() . '$')];

$verify = [];
foreach ($hashes as [$p, $h]) {
    $verify[] = ['password' => $p, 'hash' => $h, 'valid' => verify($p, $h)];
    $verify[] = ['password' => $p . 'x', 'hash' => $h, 'valid' => verify($p . 'x', $h)];
}
// What OpenEMR refuses or cannot verify on PHP 8.
$legacy = '$2a$05$abcdefghijklmnopqrstu.' . str_repeat('A', 31);
foreach ([['', $hashes[0][1]], ['x', ''], ['secret', $legacy], ['x', 'not a hash'], ['x', '*0']] as [$p, $h]) {
    $verify[] = ['password' => $p, 'hash' => $h, 'valid' => verify($p, $h)];
}

$settings = [];
$base = ['gbl_auth_hash_algo' => 'DEFAULT', 'gbl_auth_bcrypt_hash_cost' => 'DEFAULT', 'gbl_auth_argon_hash_memory_cost' => 'DEFAULT', 'gbl_auth_argon_hash_time_cost' => 'DEFAULT', 'gbl_auth_argon_hash_thread_cost' => 'DEFAULT', 'gbl_auth_sha512_rounds' => '100000'];
foreach ([
    [],
    ['gbl_auth_hash_algo' => 'BCRYPT'],
    ['gbl_auth_hash_algo' => 'BCRYPT', 'gbl_auth_bcrypt_hash_cost' => '10'],
    ['gbl_auth_hash_algo' => 'BCRYPT', 'gbl_auth_bcrypt_hash_cost' => '4'],
    ['gbl_auth_hash_algo' => 'ARGON2ID'],
    ['gbl_auth_hash_algo' => 'ARGON2ID', 'gbl_auth_argon_hash_memory_cost' => '1024', 'gbl_auth_argon_hash_time_cost' => '2', 'gbl_auth_argon_hash_thread_cost' => '1'],
    ['gbl_auth_hash_algo' => 'ARGON2I', 'gbl_auth_argon_hash_memory_cost' => '1024', 'gbl_auth_argon_hash_time_cost' => '1', 'gbl_auth_argon_hash_thread_cost' => '1'],
    ['gbl_auth_hash_algo' => 'SHA512HASH', 'gbl_auth_sha512_rounds' => '1000'],
    ['gbl_auth_hash_algo' => 'SHA512HASH'],
] as $over) {
    $g = array_merge($base, $over);
    $rows = [];
    foreach ($hashes as [$p, $h]) {
        $rows[] = ['hash' => $h, 'needs_rehash' => needs_rehash($g, $h)];
    }
    $settings[] = ['globals' => $g, 'cases' => $rows];
}

echo json_encode(['php' => PHP_VERSION, 'verify' => $verify, 'rehash' => $settings], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE), "\n";
