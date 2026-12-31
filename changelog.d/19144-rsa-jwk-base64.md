**An RSA JWK is read in any base64 that Node reads.** `createPrivateKey()`, `createPublicKey()` and `subtle.importKey("jwk")` refused members with padding, the standard alphabet or white space.
