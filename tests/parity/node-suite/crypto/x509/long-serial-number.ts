// A serial number longer than the 20 bytes RFC 5280 allows is read, as OpenSSL does.
import { X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";

const fixture = new URL("../../tls/fixtures/", import.meta.url);
for (const name of ["trust-ca-long-serial", "trust-leaf-long-serial"]) {
  const pem = readFileSync(new URL(`${name}.pem`, fixture));
  const cert = new X509Certificate(pem);
  console.log(name, cert.serialNumber.length, cert.serialNumber);
  console.log(cert.subject, "|", cert.issuer, "|", cert.ca);
  console.log(cert.validFrom, "|", cert.validTo, "|", cert.fingerprint256);
  console.log(cert.toLegacyObject().serialNumber === cert.serialNumber);
  console.log(new X509Certificate(cert.raw).serialNumber === cert.serialNumber);
  console.log(cert.toString() === pem.toString());
}
