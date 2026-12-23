// #15733: the `publicKey` of an Ed25519 or X25519 certificate is a public
// KeyObject: `typeof` is "object", and it exports to JWK and SPKI PEM like the
// key read from its private PEM. Fixtures: `openssl req -x509 -newkey ed25519`
// and an X25519 key certified by it with `openssl x509 -force_pubkey`.
import { KeyObject, X509Certificate, createPrivateKey, createPublicKey } from "node:crypto";

const ED_CRT = `-----BEGIN CERTIFICATE-----
MIIBMTCB5KADAgECAhRQUJmeS9i1qsk0CwFxzsdN6aF/gjAFBgMrZXAwHjEcMBoG
A1UEAwwTcGVycnktMTU3MzMtZWQyNTUxOTAgFw0yNjEyMTYwMTMzMDBaGA8yMTI2
MTEyMjAxMzMwMFowHjEcMBoGA1UEAwwTcGVycnktMTU3MzMtZWQyNTUxOTAqMAUG
AytlcAMhAOkmz47J6JoYULckzy3dCXxFCbOQ1WLaaVNltEJhW3TwozIwMDAdBgNV
HQ4EFgQUvm79gLwfE3X3OiAX2j9lJS5Ny98wDwYDVR0TAQH/BAUwAwEB/zAFBgMr
ZXADQQDUqQmwsNEQUo0B2DGrGbOUjZuO8djW+WQ0yAw1TtvihqYYeJ926Itst+oV
CC+uBIY2TimIJlrunmn347mUQScN
-----END CERTIFICATE-----`;
const ED_KEY = `-----BEGIN PRIVATE KEY-----
MC4CAQAwBQYDK2VwBCIEIIQIH9/SEo3EI3s6YWkSQlptVjW/yMCQbgVQVEmpB2/z
-----END PRIVATE KEY-----`;
const X_CRT = `-----BEGIN CERTIFICATE-----
MIIBQDCB86ADAgECAhQb16KaBm+rUyGbvMHpcYYdlKpVOTAFBgMrZXAwHjEcMBoG
A1UEAwwTcGVycnktMTU3MzMtZWQyNTUxOTAgFw0yNjEyMTYwMTMzMDBaGA8yMTI2
MTEyMjAxMzMwMFowHTEbMBkGA1UEAwwScGVycnktMTU3MzMteDI1NTE5MCowBQYD
K2VuAyEA0Z+4YiCidegJZ8aFK5FevyiNa5oIyKJ/L322Jr0cBAGjQjBAMB0GA1Ud
DgQWBBS5ddPwVn3KWOzkHmTRq0o4rHoimjAfBgNVHSMEGDAWgBS+bv2AvB8Tdfc6
IBfaP2UlLk3L3zAFBgMrZXADQQDGqaTc2OrdVz02SWFXwgNqj6rSPXJhU47ZWuPE
l9TB8cFo1JYf1Pb4yBxV36BJGbIChH7n7htD8fh7Sj0YqoIE
-----END CERTIFICATE-----`;
const X_KEY = `-----BEGIN PRIVATE KEY-----
MC4CAQAwBQYDK2VuBCIEIEDuHCY6aks5n4JkG/NT0GlSfjJ4EXgkdsaBV/F2bmVI
-----END PRIVATE KEY-----`;

for (const [name, crt, key] of [
  ["ed25519", ED_CRT, ED_KEY],
  ["x25519", X_CRT, X_KEY],
]) {
  const pub: any = new X509Certificate(crt).publicKey;
  console.log(name, typeof pub, pub.type, pub.asymmetricKeyType, pub instanceof KeyObject);
  const priv: any = createPrivateKey(key);
  console.log(name, "private", typeof priv, priv.type, priv.asymmetricKeyType);
  const derived: any = createPublicKey(priv);
  console.log(name, "derived", typeof derived, derived.type, derived.asymmetricKeyType);

  const jwk = pub.export({ format: "jwk" });
  console.log(name, "jwk", JSON.stringify(jwk));
  console.log(name, "jwk x matches", jwk.x === derived.export({ format: "jwk" }).x);
  console.log(name, "private jwk", JSON.stringify(priv.export({ format: "jwk" })));

  const spki = pub.export({ type: "spki", format: "pem" });
  console.log(name, "spki", JSON.stringify(spki));
  console.log(name, "spki matches", spki === derived.export({ type: "spki", format: "pem" }));
  console.log(name, "pkcs8 round-trips", priv.export({ type: "pkcs8", format: "pem" }) === key + "\n");
  const again: any = createPublicKey(spki);
  console.log(name, "spki re-import", again.type, again.asymmetricKeyType, again.equals(pub));
}
