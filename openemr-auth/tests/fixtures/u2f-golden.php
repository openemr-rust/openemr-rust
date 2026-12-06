<?php
// Usage: php make.php <path to u2flib U2F.php>
require $argv[1];
$appId = 'https://emr.example.test';
$key = openssl_pkey_new(['curve_name' => 'prime256v1', 'private_key_type' => OPENSSL_KEYTYPE_EC]);
$d = openssl_pkey_get_details($key)['ec'];
$pub = "\x04" . str_pad($d['x'], 32, "\0", STR_PAD_LEFT) . str_pad($d['y'], 32, "\0", STR_PAD_LEFT);
$b64u = fn($s) => trim(strtr(base64_encode($s), '+/', '-_'), '=');
$reg = new u2flib_server\Registration();
$reg->keyHandle = $b64u("golden-handle");
$reg->publicKey = base64_encode($pub);
$reg->certificate = base64_encode("not a certificate/");
$reg->counter = 4;
$u2f = new u2flib_server\U2F($appId);
$reqs = $u2f->getAuthenticateData([$reg]);
$clientData = json_encode(['typ' => 'navigator.id.getAssertion', 'challenge' => $reqs[0]->challenge, 'origin' => $appId]);
$prefix = hash('sha256', $appId, true) . "\x01" . pack('N', 5);
openssl_sign($prefix . hash('sha256', $clientData, true), $sig, $key, OPENSSL_ALGO_SHA256);
$resp = (object)['keyHandle' => $reg->keyHandle, 'clientData' => $b64u($clientData), 'signatureData' => $b64u(substr($prefix, 32) . $sig)];
$out = $u2f->doAuthenticate($reqs, [$reg], $resp);
echo json_encode(['stored' => json_encode($reg), 'after' => json_encode($out), 'prefix' => bin2hex($prefix), 'client_data' => $clientData, 'signature' => bin2hex($sig)]), "\n";
