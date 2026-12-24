`createPrivateKey` and the calls that take the text of a private key find the key between other PEM blocks and text, such as a certificate or `EC PARAMETERS`, and read base64 in lines of any length, as Node does.

`createPrivateKey` throws `ERR_OSSL_UNSUPPORTED` for a PEM whose key it cannot read. It returned a KeyObject whose `type` is undefined, and the error only came when the key was used. Keys that Node reads and Perry does not have now throw too: PEM encrypted with `Proc-Type`, DSA, DH, Ed448, X448, other curves, explicit EC parameters and RSA with more than two primes.
