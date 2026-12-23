// KeyObject.export({ format: "der", type }) returns a Buffer of the key in the
// encoding `type` names, and rejects a type the key cannot take (#17156).
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function der(label: string, key: crypto.KeyObject, options: any): Buffer | undefined {
  try {
    const value = key.export({ format: "der", ...options } as any) as any;
    console.log(label, Buffer.isBuffer(value), value.length === undefined ? "?" : "bytes", value[0]?.toString(16));
    return value;
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
    return undefined;
  }
}

function pemBody(pem: string): Buffer {
  return Buffer.from(pem.split("\n").filter((line) => line && !line.startsWith("-----")).join(""), "base64");
}

const ed = crypto.generateKeyPairSync("ed25519");
const x = crypto.generateKeyPairSync("x25519");
const ec = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });

for (const [name, pair] of [["ed25519", ed], ["x25519", x], ["ec", ec], ["rsa", rsa]] as const) {
  const pkcs8 = der(`${name} pkcs8`, pair.privateKey, { type: "pkcs8" })!;
  const spki = der(`${name} spki`, pair.publicKey, { type: "spki" })!;
  const pkcs8Pem = pair.privateKey.export({ type: "pkcs8", format: "pem" }) as string;
  const spkiPem = pair.publicKey.export({ type: "spki", format: "pem" }) as string;
  console.log(name, "der is the pem body", pkcs8.equals(pemBody(pkcs8Pem)), spki.equals(pemBody(spkiPem)));
  if (name !== "rsa") console.log(name, "lengths", pkcs8.length, spki.length);
}

const ecSec1 = der("ec sec1", ec.privateKey, { type: "sec1" })!;
console.log("ec sec1 length", ecSec1.length);
const rsaPkcs1 = der("rsa pkcs1 private", rsa.privateKey, { type: "pkcs1" })!;
const rsaPkcs8 = rsa.privateKey.export({ type: "pkcs8", format: "der" }) as Buffer;
console.log("rsa pkcs8 wraps pkcs1", rsaPkcs8.subarray(rsaPkcs8.length - rsaPkcs1.length).equals(rsaPkcs1));
const rsaPublicPkcs1 = der("rsa pkcs1 public", rsa.publicKey, { type: "pkcs1" })!;
const rsaSpki = rsa.publicKey.export({ type: "spki", format: "der" }) as Buffer;
console.log("rsa spki wraps pkcs1", rsaSpki.subarray(rsaSpki.length - rsaPublicPkcs1.length).equals(rsaPublicPkcs1));

const encrypted = der("ec pkcs8 encrypted", ec.privateKey, {
  type: "pkcs8", cipher: "aes-256-cbc", passphrase: "secret",
})!;
console.log("encrypted differs", !encrypted.equals(ec.privateKey.export({ type: "pkcs8", format: "der" }) as Buffer));

der("ed25519 pkcs1", ed.privateKey, { type: "pkcs1" });
der("ed25519 sec1", ed.privateKey, { type: "sec1" });
der("rsa sec1", rsa.privateKey, { type: "sec1" });
der("ec pkcs1", ec.privateKey, { type: "pkcs1" });
der("ed25519 public pkcs1", ed.publicKey, { type: "pkcs1" });
der("private spki", ed.privateKey, { type: "spki" });
der("public pkcs8", ed.publicKey, { type: "pkcs8" });
der("no type", ec.publicKey, {});
der("numeric type", ec.privateKey, { type: 5 });
der("null type", ec.privateKey, { type: null });
der("boolean cipher", rsa.privateKey, { type: "pkcs1", cipher: true });
der("null cipher", rsa.privateKey, { type: "pkcs1", cipher: null });
der("unknown type", ec.privateKey, { type: "foo" });
der("pkcs1 encrypted", rsa.privateKey, { type: "pkcs1", cipher: "aes-256-cbc", passphrase: "x" });
const ignored = der("public pkcs1, cipher ignored", rsa.publicKey, { type: "pkcs1", cipher: "aes-256-cbc", passphrase: "x" })!;
console.log("public cipher ignored", ignored.equals(rsaPublicPkcs1));
der("sec1 encrypted", ec.privateKey, { type: "sec1", cipher: "aes-256-cbc", passphrase: "x" });
