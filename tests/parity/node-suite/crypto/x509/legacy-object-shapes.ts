// `toLegacyObject()` and the text accessors for names with several values,
// every kind of alternative name, access locations and each kind of key.
import { X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";
import tls from "node:tls";
import util from "node:util";

const fixture = new URL("../../tls/fixtures/", import.meta.url);
const names = [
  "shape-names", "shape-attributes", "shape-ed25519", "shape-secp256k1", "shape-p521", "shape-rsa-exponent-3",
  "trust-leaf-v1", "trust-intermediate-no-sign", "localhost-cert",
  "strict-long-path", "strict-middle-constraints",
];
for (const name of names) {
  const cert: any = new X509Certificate(readFileSync(new URL(`${name}.pem`, fixture)));
  console.log(name, util.inspect(cert.toLegacyObject(), { depth: 5 }));
  console.log(cert.subject, cert.subjectAltName, cert.infoAccess);
}

// An email address is an IA5String, one byte for each character.
for (const name of ["shape-names", "shape-attributes"]) {
  const { raw } = new X509Certificate(readFileSync(new URL(`${name}.pem`, fixture)));
  const der = Buffer.from(raw.toString("latin1").replaceAll("a@b.c", "\xe9@b.c"), "latin1");
  const cert: any = new X509Certificate(der);
  console.log(cert.subject, cert.subjectAltName, cert.toLegacyObject().subject.emailAddress, cert.toLegacyObject().subjectaltname);
}

// A name that contains the list's separator is one name, not two.
const smuggler: any = new X509Certificate(readFileSync(new URL("shape-names.pem", fixture)));
for (const host of ["a.example", "smuggled.example", "10.0.0.1", "2001:db8::1", "2001:db8::2"]) {
  const refusal: any = tls.checkServerIdentity(host, smuggler.toLegacyObject());
  console.log(host, refusal?.code, refusal?.reason);
}
for (const name of ["a.example.com.", "a.example.com..", "*.example.com.."]) {
  const refusal: any = tls.checkServerIdentity("a.example.com", { subject: {}, subjectaltname: `DNS:${name}` } as any);
  console.log(name, refusal?.reason);
}
