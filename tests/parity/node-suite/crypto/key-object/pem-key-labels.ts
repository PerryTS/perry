// The label of a private PEM names the kind of its key: a key of another kind is
// refused, and PKCS#8 of the same kind is read.
import * as crypto from "node:crypto";

const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 }).privateKey;
const ec = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" }).privateKey;
const keys: [string, string][] = [
  ["rsa pkcs8", rsa.export({ type: "pkcs8", format: "pem" }) as string],
  ["rsa pkcs1", rsa.export({ type: "pkcs1", format: "pem" }) as string],
  ["ec pkcs8", ec.export({ type: "pkcs8", format: "pem" }) as string],
  ["ec sec1", ec.export({ type: "sec1", format: "pem" }) as string],
];
for (const label of ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY", "DSA PRIVATE KEY"]) {
  for (const [name, pem] of keys) {
    const text = pem.replace(/(BEGIN|END) .*?-----/g, `$1 ${label}-----`);
    for (const create of [crypto.createPrivateKey, crypto.createPublicKey]) {
      try {
        const key = create(text);
        console.log(label, name, key.type, key.asymmetricKeyType);
      } catch (e: any) {
        console.log(label, name, e.name, e.code, e.message);
      }
    }
  }
}
