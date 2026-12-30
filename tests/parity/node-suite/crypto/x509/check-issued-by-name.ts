// checkIssued() compares names, key identifiers, the kind of key and its usage,
// for every kind of key. It does not check the signature.
import { X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";

const fixture = new URL("../../tls/fixtures/", import.meta.url);
const names = [
  "issuer-root", "issuer-middle", "issuer-decoy", "issuer-leaf-middle", "issuer-name", "issuer-name-other-case",
  "issuer-name-utf8", "issuer-leaf-name", "issuer-brainpool", "issuer-leaf-brainpool", "issuer-pss", "issuer-leaf-pss",
  "issuer-renewed", "issuer-expired", "issuer-leaf-renewed",
  "trust-ca", "trust-intermediate", "trust-intermediate-no-sign", "trust-intermediate-expired", "trust-leaf-by-intermediate",
  "trust-leaf-v1", "shape-ed25519", "shape-p521", "shape-may-not-sign", "localhost-cert",
  "strict-root", "strict-middle", "strict-middle-key-id", "strict-middle-key-usage", "strict-leaf", "strict-leaf-key-id",
];
const certs = names.map((name) => new X509Certificate(readFileSync(new URL(`${name}.pem`, fixture))));
for (const [index, cert] of certs.entries()) {
  console.log(names[index], "by", names.filter((_, other) => cert.checkIssued(certs[other])).join(" "));
}
