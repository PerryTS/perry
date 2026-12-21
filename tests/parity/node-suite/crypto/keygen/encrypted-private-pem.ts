// #15733: a `cipher` in `privateKeyEncoding` or `export()` yields an encrypted
// PKCS#8 PEM that the passphrase opens, and an incomplete or unknown request
// throws: the private key is never returned in the clear instead. A JWK cannot
// be encrypted, so exporting one with a passphrase throws for every key type.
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

for (const cipher of [5, true]) attempt("cipher " + cipher, () => privateKey.export({ type: "pkcs8", format: "pem", cipher } as any) as string);
for (const bad of [123, {}, true, null]) attempt("passphrase " + JSON.stringify(bad), () => privateKey.export({ ...encrypted, passphrase: bad }) as string);
attempt("both null", () => privateKey.export({ ...encrypted, cipher: null, passphrase: null }) as string);
attempt("bytes passphrase", () => privateKey.export({ ...encrypted, passphrase: new Uint8Array([1, 2]) }) as string);

const jwk = (key: any, extra: any) => () => Object.keys(key.export({ format: "jwk", ...extra })).join();
for (const [type, options] of [...cases, ["ec", { namedCurve: "secp384r1" }], ["ml-kem-512", {}]] as [string, any][]) {
  const pair: any = crypto.generateKeyPairSync(type as any, options);
  attempt(type + " jwk encrypted", jwk(pair.privateKey, { cipher: "aes-256-cbc", passphrase }));
  attempt(type + " jwk passphrase", jwk(pair.privateKey, { passphrase }));
}
attempt("jwk null passphrase", jwk(privateKey, { passphrase: null }));
attempt("jwk undefined passphrase", jwk(privateKey, { passphrase: undefined }));
attempt("public jwk ignores passphrase", jwk(publicKey, { cipher: "aes-256-cbc", passphrase }));

for (const [type, options] of cases) {
  for (const format of ["der", "jwk"]) {
    for (const request of [{ cipher: "aes-256-cbc" }, { passphrase }, { cipher: "nope", passphrase }, { cipher: 5, passphrase }]) {
      attempt([type, format, Object.entries(request)].join(" "), () => crypto.generateKeyPairSync(type as any, { ...options, privateKeyEncoding: { type: "pkcs8", format, ...request } } as any).privateKey as any);
    }
  }
}
