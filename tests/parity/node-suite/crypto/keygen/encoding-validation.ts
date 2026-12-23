import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

const base = { namedCurve: "secp256k1", modulusLength: 1024 };

function shape(key: any): string {
  if (Buffer.isBuffer(key)) return `der ${key[0]}`;
  if (typeof key === "string") return key.split("\n")[0];
  return key instanceof crypto.KeyObject ? key.type : Object.keys(key).join();
}

function attempt(label: string, type: string, options: any) {
  try {
    const pair = crypto.generateKeyPairSync(type as any, options) as any;
    console.log(label, shape(pair.publicKey), "|", shape(pair.privateKey));
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

for (const paramEncoding of ["named", null, undefined, "bad", "NAMED", 5, {}]) {
  attempt("paramEncoding", "ec", { ...base, paramEncoding });
}
for (const type of ["ec", "rsa", "ed25519", "x25519", "ml-kem-512"]) {
  for (const publicKeyEncoding of [
    { type: "spki", format: "pem" },
    { type: "spki", format: "der" },
    { type: "pkcs1", format: "pem" },
    { type: "pkcs1", format: "der" },
    { type: "spki", format: "bad" },
    { type: "spki", format: "PEM" },
    { type: "spki", format: 5 },
    { type: "spki" },
    { type: "pkcs8", format: "pem" },
    { type: "bad", format: "jwk" },
    { format: "der" },
    {},
    5,
    "pem",
    null,
  ]) {
    attempt(`${type} public ${JSON.stringify(publicKeyEncoding)}`, type, { ...base, publicKeyEncoding });
  }
  for (const privateKeyEncoding of [
    { type: "pkcs8", format: "pem" },
    { type: "pkcs8", format: "der" },
    { type: "sec1", format: "pem" },
    { type: "sec1", format: "der" },
    { type: "pkcs1", format: "pem" },
    { type: "pkcs1", format: "der" },
    { type: "pkcs8", format: "bad" },
    { type: "pkcs8", format: null },
    { type: "spki", format: "pem" },
    { format: "pem" },
    { type: "pkcs8", format: "der", cipher: "aes-256-cbc", passphrase: "secret" },
    { type: "pkcs8", format: "der", cipher: "aes-256-cbc" },
    { type: "pkcs8", format: "der", cipher: 5, passphrase: "secret" },
    { type: "pkcs8", format: "der", passphrase: "secret" },
    { type: "pkcs8", format: "der", cipher: "bad", passphrase: "secret" },
    { type: "sec1", format: "der", cipher: "aes-256-cbc", passphrase: "secret" },
    5,
    null,
  ]) {
    attempt(`${type} private ${JSON.stringify(privateKeyEncoding)}`, type, { ...base, privateKeyEncoding });
  }
  const jwk = { format: "jwk" };
  if (type !== "ml-kem-512") {
    attempt(`${type} jwk`, type, { ...base, publicKeyEncoding: jwk, privateKeyEncoding: jwk });
  }
}

// Node checks the encodings, then paramEncoding, then the curve.
const bad = { type: "x", format: "y" };
attempt("order", "ec", { namedCurve: "nope", paramEncoding: "bad", publicKeyEncoding: bad, privateKeyEncoding: bad });
attempt("order", "ec", { namedCurve: "nope", paramEncoding: "bad" });
attempt("order", "ec", { namedCurve: 5, paramEncoding: "bad" });
attempt("type", "no-such-type", {});
for (const options of [{ ...base, paramEncoding: "bad" }, { ...base, publicKeyEncoding: bad }]) {
  try {
    crypto.generateKeyPair("ec", options as any, () => console.log("called"));
  } catch (error: any) {
    console.log("callback form", error.code, error.message);
  }
}

for (const type of ["ec", "rsa"]) {
  const encoding = { type: "pkcs8", format: "der", cipher: "aes-256-cbc", passphrase: "secret" };
  const pair = crypto.generateKeyPairSync(type as any, {
    ...base,
    publicKeyEncoding: { type: "spki", format: "der" },
    privateKeyEncoding: encoding,
  } as any) as any;
  const privateKey = crypto.createPrivateKey({ key: pair.privateKey, format: "der", type: "pkcs8", passphrase: "secret" });
  const publicKey = crypto.createPublicKey({ key: pair.publicKey, format: "der", type: "spki" });
  const signature = crypto.sign("sha256", Buffer.from("x"), privateKey);
  console.log(type, "encrypted der pair:", crypto.verify("sha256", Buffer.from("x"), publicKey, signature));
}
