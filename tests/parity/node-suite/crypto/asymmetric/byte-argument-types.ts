// Data, signatures, tags and contexts are bytes; any other value is rejected
// by its name.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const { publicKey, privateKey } = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const mlDsa = (crypto as any).generateKeyPairSync("ml-dsa-44");
const x25519 = crypto.generateKeyPairSync("x25519");
const data = Buffer.from("a");
const signature = crypto.sign("sha256", data, privateKey);
const gcm = [Buffer.alloc(16), Buffer.alloc(12)] as const;

for (const value of [1.1, {}, true] as any[]) {
  const label = JSON.stringify(value);
  attempt("sign data " + label, () => crypto.sign("sha256", value, privateKey));
  attempt("verify data " + label, () => crypto.verify("sha256", value, publicKey, signature));
  attempt("verify signature " + label, () => crypto.verify("sha256", data, publicKey, value));
  attempt("createVerify signature " + label, () =>
    crypto.createVerify("sha256").update(data).verify(publicKey, value));
  attempt("setAAD " + label, () => crypto.createCipheriv("aes-128-gcm", ...gcm).setAAD(value));
  attempt("setAuthTag " + label, () => crypto.createDecipheriv("aes-128-gcm", ...gcm).setAuthTag(value));
  attempt("ciphertext " + label, () => (crypto as any).decapsulate(x25519.privateKey, value));
  attempt("context " + label, () =>
    crypto.sign(null, data, { key: mlDsa.privateKey, context: value } as any));
}
attempt("context string", () => crypto.sign(null, data, { key: mlDsa.privateKey, context: "x" } as any));

for (const bytes of [data, new Uint8Array(data), new DataView(new Uint8Array(data).buffer)]) {
  attempt("bytes", () => crypto.verify("sha256", bytes, publicKey, signature));
}
