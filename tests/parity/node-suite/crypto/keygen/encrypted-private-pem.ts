// #15733: a `cipher` in `privateKeyEncoding` or `export()` yields an encrypted
// PKCS#8 PEM that the passphrase opens, and an incomplete or unknown request
// throws: the private key is never returned in the clear instead.
import * as crypto from "node:crypto";

const passphrase = "secret passphrase";
const encrypted: any = { type: "pkcs8", format: "pem", cipher: "aes-256-cbc", passphrase };
const marker = (pem: string) => pem.split("\n")[0];
const attempt = (label: string, run: () => string) => {
  try {
    console.log(label, marker(run()));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};

const cases: [string, any][] = [["rsa", { modulusLength: 1024 }], ["ec", { namedCurve: "prime256v1" }], ["ed25519", {}], ["x25519", {}], ["ml-dsa-44", {}]];
for (const [type, options] of cases) {
  const pair: any = crypto.generateKeyPairSync(type as any, { ...options, privateKeyEncoding: encrypted });
  const key = crypto.createPrivateKey({ key: pair.privateKey, passphrase });
  console.log(type, "generated", marker(pair.privateKey), key.type, key.asymmetricKeyType);
  console.log(type, "opens", crypto.createPublicKey(key).equals(pair.publicKey));
  const exported = key.export(encrypted) as string;
  console.log(type, "exported", marker(exported), crypto.createPrivateKey({ key: exported, passphrase }).equals(key));
}

const { publicKey, privateKey } = crypto.generateKeyPairSync("ed25519");
attempt("public key ignores cipher", () => publicKey.export({ ...encrypted, type: "spki" }) as string);
attempt("no passphrase", () => privateKey.export({ ...encrypted, passphrase: undefined }) as string);
attempt("no cipher", () => privateKey.export({ ...encrypted, cipher: undefined }) as string);
attempt("unknown cipher", () => privateKey.export({ ...encrypted, cipher: "nope" }) as string);
for (const bad of [{ passphrase: undefined }, { cipher: "nope" }]) {
  attempt("generate " + Object.keys(bad), () => crypto.generateKeyPairSync("ed25519", { publicKeyEncoding: { type: "spki", format: "pem" }, privateKeyEncoding: { ...encrypted, ...bad } }).privateKey);
}
