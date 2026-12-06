<?php
// Golden values for AC4.68, made by OpenEMR 8.6.0's own PasswordBasedCrypto
// under PHP 8.6. Usage: php password-crypto-golden.php <openemr-src>
//   prints: a current-version value, one of an empty string, a version 3
//   value (laid out as decryptV2V3 reads it), and a value with fixed salt and
//   IV made by hand from deriveKeys' steps;
// php password-crypto-golden.php <openemr-src> <value> <password>
//   decrypts a value with OpenEMR's class and prints it.
$src = $argv[1];
require "$src/src/Common/Crypto/CryptoGenException.php";
require "$src/src/Common/Crypto/KeyVersion.php";
require "$src/src/Common/Crypto/PasswordBasedCrypto.php";
use OpenEMR\Common\Crypto\KeyVersion;
use OpenEMR\Common\Crypto\PasswordBasedCrypto;
$crypto = new PasswordBasedCrypto(KeyVersion::CURRENT);
if (isset($argv[2])) {
    echo $crypto->decrypt($argv[2], $argv[3]), "\n";
    exit;
}
$hash = '$2y$12$abcdefghijklmnopqrstuuJ8yS3QG0n8ZbXyzZ3m5bE0V3k1d2e3W';
echo $crypto->encrypt('JBSWY3DPEHPK3PXP', $hash), "\n";
echo $crypto->encrypt('', 'pass-Word-1'), "\n";
$key = hash('sha256', 'pass-Word-1', true);
$iv = str_repeat("\x07", 16);
$enc = openssl_encrypt('caf' . "\u{e9}", 'aes-256-cbc', $key, OPENSSL_RAW_DATA, $iv);
echo '003' . base64_encode(hash_hmac('sha256', $iv . $enc, $key, true) . $iv . $enc), "\n";
$salt = str_repeat("\x01", 32);
$iv = str_repeat("\x02", 16);
$pre = hash_pbkdf2('sha384', 'pass-Word-1', $salt, 100000, 32, true);
$ek = hash_hkdf('sha384', $pre, 32, 'aes-256-encryption', $salt);
$ak = hash_hkdf('sha384', $pre, 32, 'sha-384-authentication', $salt);
$enc = openssl_encrypt('JBSWY3DPEHPK3PXP', 'aes-256-cbc', $ek, OPENSSL_RAW_DATA, $iv);
echo '007' . base64_encode($salt . hash_hmac('sha384', $iv . $enc, $ak, true) . $iv . $enc), "\n";
