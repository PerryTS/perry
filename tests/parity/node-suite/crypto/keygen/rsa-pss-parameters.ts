// An rsa-pss key keeps its parameters, and refuses a signature against them.
import * as crypto from "node:crypto";
const c: any = crypto;
const data = Buffer.from("x");
const text = (v: any) => JSON.stringify(v, (_k, x) => (typeof x === "bigint" ? `${x}n` : x));
const tried = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.code; } };

console.log(crypto.generateKeyPairSync("rsa", { modulusLength: 1024 }).publicKey.asymmetricKeyDetails);
const choices: any[] = [
  {},
  { hashAlgorithm: "sha256" },
  { hashAlgorithm: "sha256", saltLength: 32 },
  { hashAlgorithm: "sha1", mgf1HashAlgorithm: "sha512", saltLength: 20 },
  { saltLength: 20 },
  { hashAlgorithm: "zz" },
  { saltLength: -1 },
];
for (const choice of choices) {
  console.log(text(choice));
  try {
    const { publicKey, privateKey } = c.generateKeyPairSync("rsa-pss", { modulusLength: 1024, ...choice });
    console.log(" ", publicKey.asymmetricKeyType, privateKey.asymmetricKeyType, text(publicKey.asymmetricKeyDetails));
    const again = crypto.createPublicKey(publicKey.export({ format: "pem", type: "spki" }));
    console.log(" ", again.equals(publicKey), text(again.asymmetricKeyDetails) === text(privateKey.asymmetricKeyDetails));
    if (choice.mgf1HashAlgorithm) continue;
    for (const hash of ["sha256", "sha1"]) {
      for (const options of [{}, { padding: crypto.constants.RSA_PKCS1_PADDING }, { saltLength: 10 }]) {
        console.log("  sign", hash, text(options), tried(() =>
          c.verify(hash, data, publicKey, c.sign(hash, data, { key: privateKey, ...options }))));
      }
    }
  } catch (e: any) {
    console.log(" ", e.name, e.code);
  }
}
const pair = crypto.generateKeyPairSync("rsa-pss", { modulusLength: 1024 });
console.log("publicEncrypt", tried(() => crypto.publicEncrypt(pair.publicKey, data)));
console.log("jwk", tried(() => pair.publicKey.export({ format: "jwk" })));
console.log("from the private key", crypto.createPublicKey(pair.privateKey).equals(pair.publicKey));
