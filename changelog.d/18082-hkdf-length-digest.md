`crypto.hkdf` and `hkdfSync` throw for an invalid length, an unknown digest, a key longer than 255 blocks and a missing callback, as Node does. They returned an empty key for an invalid length and used SHA-256 for a digest they did not know, `md5` and `sha512-256` included; both are now derived with their own digest.

A key that was derived with `md5` or `sha512-256` changes. Both, and `pbkdf2`, accept the other OpenSSL names of their digests, such as `RSA-SHA256`.
