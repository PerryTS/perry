// checkIssued() needs an issuer whose kind of key makes the signature that the
// certificate has, and whose own issuer is the one that the authority key
// identifier names. All issuers with one of six kinds of key have one name.
import { X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../fixtures/check_issued/certs.pem", import.meta.url), "utf8");
const certs = text.split(/(?<=-----END CERTIFICATE-----\n)/).map((pem) => new X509Certificate(pem));
const issuers = ["rsa", "rsa-pss", "dsa", "ec", "ed25519", "ml-dsa-44", "mid of root a", "mid of root b"];
const issued = [
  "rsa", "rsa with sha3", "rsa-pss", "rsa-pss by an rsa key", "dsa", "dsa with sha3",
  "ec", "ec with sha3", "ed25519", "ml-dsa-44", "mid of root a",
];
console.log(certs.length === issuers.length + issued.length);
for (const [index, name] of [...issuers, ...issued.map((name) => `signed by ${name}`)].entries()) {
  const found = issuers.filter((_, issuer) => certs[index].checkIssued(certs[issuer]));
  console.log(name, "|", found.join(", "));
}
