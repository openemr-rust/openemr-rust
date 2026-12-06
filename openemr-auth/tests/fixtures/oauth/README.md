# OAuth 2 key fixtures

Synthetic test keys, not secrets. PHP 8.6 with OpenSSL made them as
OpenEMR's `OAuth2KeyConfig` does (`openssl_pkey_new` and
`openssl_pkey_export` with AES-256-CBC), under the passphrase in
`passphrase.txt`. `jwk.json` is the key as OpenEMR's
`OAuth2PublicJsonWebKeyController` serves it, and `signature.b64` is
PHP's RS256 signature (`openssl_sign`, SHA-256) of the bytes `synthetic`.
