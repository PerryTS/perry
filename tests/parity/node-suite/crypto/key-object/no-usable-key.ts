// A key that cannot sign, verify or decrypt is an error, never an empty result.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const data = Buffer.from("a");
const pairs: Record<string, any> = {
  ec: crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" }),
  rsa: crypto.generateKeyPairSync("rsa", { modulusLength: 1024 }),
  small: crypto.generateKeyPairSync("rsa", { modulusLength: 512 }),
  ed25519: crypto.generateKeyPairSync("ed25519"),
  x25519: crypto.generateKeyPairSync("x25519"),
  mldsa: (crypto as any).generateKeyPairSync("ml-dsa-44"),
  mlkem: (crypto as any).generateKeyPairSync("ml-kem-512"),
};
const secret = crypto.createSecretKey(data);
const edPublic = pairs.ed25519.publicKey;
const keys: [string, any, any][] = [
  ...Object.entries(pairs).map(([name, pair]): [string, any, any] => [name, pair.privateKey, pair.publicKey]),
  ["text", "no key", "no key"],
  ["{ key: text }", { key: "no key" }, { key: "no key" }],
  ["Ed25519 public PEM", edPublic.export({ format: "pem", type: "spki" }), edPublic],
  ["public KeyObject", edPublic, edPublic],
  ["{ key: public KeyObject }", { key: edPublic }, { key: edPublic }],
  ["secret KeyObject", secret, secret],
  ["{ key: secret KeyObject }", { key: secret }, { key: secret }],
];

for (const algorithm of [null, undefined, "sha256", "SHA-512", "nope", ""] as any[]) {
  for (const [name, privateKey, publicKey] of keys) {
    const label = `${JSON.stringify(algorithm)} ${name}`;
    attempt("sign " + label, () => crypto.sign(algorithm, data, privateKey).length > 0);
    attempt("verify " + label, () => crypto.verify(algorithm, data, publicKey, data));
  }
}
attempt("sign md5 x25519", () => crypto.sign("md5", data, pairs.x25519.privateKey));
attempt("default digest", () => {
  const { privateKey, publicKey } = pairs.ec;
  return crypto.verify("sha256", data, publicKey, crypto.sign(null, data, privateKey));
});

for (const [name, privateKey, publicKey] of keys) {
  attempt("createSign " + name, () => crypto.createSign("sha512").update(data).sign(privateKey).length > 0);
  attempt("createVerify " + name, () => crypto.createVerify("sha512").update(data).verify(publicKey, data));
}
for (const key of [null, undefined, "", 0, false] as any[]) {
  const label = JSON.stringify(key);
  attempt("sign key " + label, () => crypto.sign("sha256", data, key));
  attempt("createSign key " + label, () => crypto.createSign("sha256").update(data).sign(key));
}
attempt("sign checks the data first", () => crypto.sign("sha256", 1 as any, null as any));

const small = pairs.small.privateKey;
const pss = { key: small, padding: crypto.constants.RSA_PKCS1_PSS_PADDING };
attempt("PSS digest too large", () => crypto.sign("sha512", data, pss));
attempt("PSS salt too large", () => crypto.sign("sha256", data, { ...pss, saltLength: 200 }));

const signer = crypto.createSign("sha256").update(data);
attempt("no key", () => signer.sign(null as any));
attempt("a bad key", () => signer.sign("no key"));
attempt("a good key after a bad one", () => signer.sign(pairs.ec.privateKey).length > 0);
attempt("a used handle", () => signer.sign(pairs.ec.privateKey));

for (const [name, key] of [["text", "no key"], ["ec", pairs.ec.privateKey]] as [string, any][]) {
  attempt("publicEncrypt " + name, () => crypto.publicEncrypt(key, data));
  attempt("privateDecrypt " + name, () => crypto.privateDecrypt(key, data));
}
attempt("privateEncrypt text", () => crypto.privateEncrypt("no key", data));
attempt("publicDecrypt text", () => crypto.publicDecrypt("no key", data));
const large = Buffer.alloc(200);
attempt("publicEncrypt too large", () => crypto.publicEncrypt(pairs.small.publicKey, large));
attempt("privateEncrypt too large", () => crypto.privateEncrypt(small, large));
attempt("privateDecrypt not encrypted", () => crypto.privateDecrypt(small, Buffer.alloc(64)));
attempt("publicDecrypt not encrypted", () => crypto.publicDecrypt(pairs.small.publicKey, Buffer.alloc(64)));

const { encapsulate, decapsulate } = crypto as any;
attempt("encapsulate text", () => encapsulate("no key"));
attempt("decapsulate text", () => decapsulate("no key", data));
attempt("encapsulate secret", () => encapsulate(secret));
attempt("decapsulate public", () => decapsulate(edPublic, data));
attempt("decapsulate checks the ciphertext first", () => decapsulate("no key", 1));

const jobs: [string, any, any][] = [
  ["x25519", null, pairs.x25519],
  ["ed25519 with a digest", "sha256", pairs.ed25519],
  ["unknown digest", "nope", pairs.ec],
  ["text", null, { privateKey: "no key", publicKey: "no key" }],
];
for (const [name, algorithm, { privateKey, publicKey }] of jobs) {
  await new Promise<void>((done) => {
    const report = (error: any, value: any) => {
      console.log("callback", name, error?.code, error?.message, value);
      done();
    };
    try {
      crypto.sign(algorithm, data, privateKey, report);
    } catch (error: any) {
      console.log("threw", name, error.code);
      done();
    }
  });
  await new Promise<void>((done) => {
    try {
      crypto.verify(algorithm, data, publicKey, data, (error: any, value: any) => {
        console.log("callback", name, error?.code, value);
        done();
      });
    } catch (error: any) {
      console.log("threw", name, error.code);
      done();
    }
  });
}
