<?php
// OpenEMR 8.6.0's src/Common/Auth/AuthHash.php (72d558ee): verify() is
// passwordVerify(), needs_rehash() is passwordNeedsRehash(), with the globals
// passed in as an array instead of read from OEGlobalsBag, and logging
// removed. check_integer() is library/sanitize.inc.php's. Keep these in step
// with those files. Used by vectors.php and check.php (AC4.20-AC4.24).

function check_integer($value): bool
{
    return (empty(preg_match('/[^0-9]/', (string) $value)));
}

function settings_resolve(array $g): array
{
    $algo = $g['gbl_auth_hash_algo'];
    if ($algo == "DEFAULT") {
        $algo = PASSWORD_DEFAULT == PASSWORD_BCRYPT ? "BCRYPT" : (PASSWORD_DEFAULT == PASSWORD_ARGON2I ? "ARGON2I" : (PASSWORD_DEFAULT == PASSWORD_ARGON2ID ? "ARGON2ID" : "DEFAULT"));
    }
    $options = [];
    if ($algo == "ARGON2ID" || $algo == "ARGON2I") {
        $constant = $algo == "ARGON2ID" ? PASSWORD_ARGON2ID : PASSWORD_ARGON2I;
        foreach (['memory_cost' => 'gbl_auth_argon_hash_memory_cost', 'time_cost' => 'gbl_auth_argon_hash_time_cost', 'threads' => 'gbl_auth_argon_hash_thread_cost'] as $option => $global) {
            if ($g[$global] != "DEFAULT" && check_integer($g[$global])) {
                $options[$option] = $g[$global];
            }
        }
    } elseif ($algo == "BCRYPT") {
        $constant = PASSWORD_BCRYPT;
        if ($g['gbl_auth_bcrypt_hash_cost'] != "DEFAULT" && check_integer($g['gbl_auth_bcrypt_hash_cost'])) {
            $options = ['cost' => $g['gbl_auth_bcrypt_hash_cost']];
        }
    } elseif ($algo == "SHA512HASH") {
        $constant = $algo;
        $options = ['rounds' => check_integer($g['gbl_auth_sha512_rounds']) ? $g['gbl_auth_sha512_rounds'] : 100000];
    } else {
        $constant = PASSWORD_DEFAULT;
    }
    return [$algo, $constant, $options];
}

function needs_rehash(array $g, string $hash): bool
{
    [$algo, $constant, $options] = settings_resolve($g);
    if ($algo == "SHA512HASH") {
        if (empty(preg_match('/^\$6\$rounds=/', $hash))) {
            return true;
        }
        preg_match('/^\$6\$rounds=([0-9]*)\$/', $hash, $matches);
        return $matches[1] != $options['rounds'];
    } elseif (!empty(preg_match('/^\$6\$rounds=/', $hash))) {
        return true;
    }
    return empty($options) ? password_needs_rehash($hash, $constant) : password_needs_rehash($hash, $constant, $options);
}

function verify(string $password, string $hash): bool
{
    if (empty($password) || empty($hash)) {
        return false;
    }
    if (!empty(preg_match('/^\$6\$rounds=/', $hash))) {
        return hash_equals($hash, crypt($password, $hash));
    }
    $valid = password_verify($password, $hash);
    if (!$valid && !empty(preg_match('/^\$2a\$05\$/', $hash)) && substr($hash, 28, 1) === '.') {
        $fixedSalt = substr($hash, 0, 28) . "$";
        $valid = strlen($fixedSalt) === 29 && hash_equals($hash, crypt($password, $fixedSalt));
    }
    return $valid;
}

