A class can extend `X509Certificate` and `KeyObject`, `JSON.stringify` writes a certificate as its PEM, and `checkIssued()` follows OpenSSL for every kind of key.
