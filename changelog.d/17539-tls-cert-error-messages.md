- **`tls.connect` certificate failures say what Node says.** A self-signed
  server certificate now fails with `err.message` `self-signed certificate`
  instead of rustls's `invalid peer certificate: Other(OtherError(CaUsedAsEndEntity))`,
  and a host name the certificate does not cover gets Node's
  `checkServerIdentity` reason (`Host: example.com. is not in the cert's
  altnames: DNS:localhost, IP Address:127.0.0.1`, or `IP: 10.0.0.9 is not in
  the cert's list: 127.0.0.1`) instead of rustls's name list. `err.code` was
  already Node's. Node's `--use-system-ca` hint is not copied (#15314).
