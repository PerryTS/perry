// #15733: an Ed25519 certificate's `publicKey`, and an Ed25519 PKCS#8 / SPKI
// PEM, are KeyObjects that sign, verify, export and derive like node's.
// Fixtures are a self-signed test key pair.
import { X509Certificate, createPrivateKey, createPublicKey, sign, verify } from "node:crypto";

const ED_CRT = `-----BEGIN CERTIFICATE-----
MIIBIzCB1qADAgECAhRpmbMkiyH4XVXAzKj08WAmYh+OUzAFBgMrZXAwGDEWMBQG
A1UEAwwNcGVycnktZWQyNTUxOTAeFw0yNjEyMDgxMTQ1MTVaFw0zNjEyMDUxMTQ1
MTVaMBgxFjAUBgNVBAMMDXBlcnJ5LWVkMjU1MTkwKjAFBgMrZXADIQDbWzQ+CynL
jCLaB4ef6ycwcDKrxLMqviyRmgxBQCLgb6MyMDAwHQYDVR0OBBYEFEBu0WxGDF4u
pz9iDGYbaG0QYwo3MA8GA1UdEwEB/wQFMAMBAf8wBQYDK2VwA0EAG+FTqSe2IxKU
Z5kIMx0a8aAmQ4xXnwSHrRvk79w3rho5xmaXoP0JQ41VbIlb2hHxm7FaW+OH6yCd
sob3I3LQAQ==
-----END CERTIFICATE-----`;
const ED_KEY = `-----BEGIN PRIVATE KEY-----
MC4CAQAwBQYDK2VwBCIEIF/c5cRZaoKSF7OFCXcKMxEiEo1mjLqmlnSk7psCegGM
-----END PRIVATE KEY-----`;

const cert = new X509Certificate(ED_CRT);
const pub: any = cert.publicKey;
console.log("cert.publicKey", typeof pub, pub.type, pub.asymmetricKeyType);
const priv = createPrivateKey(ED_KEY);
console.log("private", priv.type, priv.asymmetricKeyType);
const derived = createPublicKey(priv);
console.log("derived", derived.type, derived.asymmetricKeyType);
console.log("same x", pub.export({ format: "jwk" }).x === derived.export({ format: "jwk" }).x);
const spkiPem = pub.export({ type: "spki", format: "pem" }) as string;
const fromSpki = createPublicKey(spkiPem);
console.log("from spki pem", fromSpki.type, fromSpki.asymmetricKeyType, fromSpki.export({ format: "jwk" }).x === derived.export({ format: "jwk" }).x);
const signature = sign(null, Buffer.from("message"), priv);
console.log("verify with cert key", verify(null, Buffer.from("message"), pub, signature));
console.log("verify with spki key", verify(null, Buffer.from("message"), fromSpki, signature));
