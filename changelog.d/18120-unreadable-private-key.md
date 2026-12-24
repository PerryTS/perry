`createPrivateKey` and the calls that take the text of a private key find the key between other PEM blocks and text, such as a certificate or `EC PARAMETERS`, and read base64 in lines of any length, as Node does. The text around the key can be in any encoding. After an empty line in the block, the lines must have 64 characters.

`createPrivateKey` throws `ERR_OSSL_UNSUPPORTED` for a PEM whose key it cannot read. It returned a KeyObject whose `type` is undefined, and the error only came when the key was used.

A key of a type Perry cannot use is still a private key: for DSA, DH, Ed448, X448, SLH-DSA, other curves, explicit EC parameters and RSA with more than two primes, `createPrivateKey` returns a KeyObject with `type` `"private"` and the `asymmetricKeyType` of Node. It can be exported as `pkcs8`; every other use throws.
