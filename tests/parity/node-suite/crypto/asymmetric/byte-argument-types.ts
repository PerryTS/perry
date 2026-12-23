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
const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const data = Buffer.from("a");
const signature = crypto.sign("sha256", data, privateKey);
const gcm = [Buffer.alloc(16), Buffer.alloc(12)] as const;

for (const value of [1.1, 1, {}, true, null, undefined] as any[]) {
  const label = JSON.stringify(value);
  attempt("sign data " + label, () => crypto.sign("sha256", value, privateKey));
  attempt("verify data " + label, () => crypto.verify("sha256", value, publicKey, signature));
  attempt("verify signature " + label, () => crypto.verify("sha256", data, publicKey, value));
  attempt("createVerify signature " + label, () =>
    crypto.createVerify("sha256").update(data).verify(publicKey, value));
  attempt("setAAD " + label, () => crypto.createCipheriv("aes-128-gcm", ...gcm).setAAD(value));
  attempt("setAuthTag " + label, () => crypto.createDecipheriv("aes-128-gcm", ...gcm).setAuthTag(value));
  attempt("publicEncrypt " + label, () => crypto.publicEncrypt(rsa.publicKey, value));
  attempt("privateDecrypt " + label, () => crypto.privateDecrypt(rsa.privateKey, value));
  attempt("privateEncrypt " + label, () => crypto.privateEncrypt(rsa.privateKey, value));
  attempt("publicDecrypt " + label, () => crypto.publicDecrypt(rsa.publicKey, value));
  attempt("createSecretKey " + label, () => crypto.createSecretKey(value));
  attempt("createSign " + label, () => crypto.createSign(value));
  attempt("createVerify " + label, () => crypto.createVerify(value));
  attempt("ciphertext " + label, () => (crypto as any).decapsulate(x25519.privateKey, value));
  attempt("context " + label, () =>
    crypto.sign(null, data, { key: mlDsa.privateKey, context: value } as any).length);
}
attempt("context string", () => crypto.sign(null, data, { key: mlDsa.privateKey, context: "x" } as any));

for (const bytes of [data, new Uint8Array(data), new DataView(new Uint8Array(data).buffer)]) {
  attempt("bytes", () => crypto.verify("sha256", bytes, publicKey, signature));
}
attempt("createSign digest", () => crypto.createSign("nope"));
attempt("createVerify digest", () => crypto.createVerify("nope"));
attempt("createSecretKey encoding", () => crypto.createSecretKey("ab", "nope" as any));
attempt("createSecretKey hex", () => crypto.createSecretKey("ab", "hex").export().toString("hex"));
const { publicEncrypt, privateDecrypt } = crypto;
attempt("rsa bytes", () => privateDecrypt(rsa.privateKey, publicEncrypt(rsa.publicKey, "text" as any)).toString());
attempt("rsa named import", () => publicEncrypt(rsa.publicKey, {} as any));

// The types of both arguments are checked before the key is parsed.
const rsaFunctions = { publicEncrypt, privateDecrypt, privateEncrypt: crypto.privateEncrypt, publicDecrypt: crypto.publicDecrypt };
for (const [name, run] of Object.entries(rsaFunctions) as [string, any][]) {
  for (const key of ["garbage", { key: "garbage" }, publicKey, 1]) {
    const label = name + " " + (typeof key === "string" ? key : typeof key);
    attempt(label + " number", () => run(key, 1));
    attempt(label + " object", () => run(key, {}));
    if (key !== publicKey) attempt(label + " bytes", () => run(key, data));
  }
}
// So it is for every form of key: DER, encrypted and JWK.
const right = { cipher: "aes-256-cbc", passphrase: "right" } as const;
const encrypted = rsa.privateKey.export({ type: "pkcs8", format: "pem", ...right });
const encryptedDer = rsa.privateKey.export({ type: "pkcs8", format: "der", ...right });
const forms: Record<string, unknown> = {
  spki: { key: data, format: "der", type: "spki" },
  pkcs8: { key: data, format: "der", type: "pkcs8" },
  "unknown type": { key: data, format: "der", type: "nope" },
  "no passphrase": encrypted,
  "wrong passphrase": { key: encrypted, passphrase: "wrong" },
  "number passphrase": { key: encrypted, passphrase: 1 },
  "der without passphrase": { key: encryptedDer, format: "der", type: "pkcs8" },
  jwk: { key: { kty: "RSA" }, format: "jwk" },
  "jwk number": { key: 1, format: "jwk" },
};
for (const [name, run] of Object.entries(rsaFunctions) as [string, any][]) {
  for (const [form, key] of Object.entries(forms)) attempt(name + " " + form, () => run(key, 1));
}
// An encoding that is a string is a name, whatever it holds; any other value is utf8.
for (const encoding of ["a\ud800b", "\ud800", "", 5, {}, null] as any[]) {
  attempt("createSecretKey encoding " + JSON.stringify(encoding), () => {
    try {
      return (crypto.createSecretKey as any)("abcd", encoding).export().toString();
    } catch (error: any) {
      return error.code + " " + JSON.stringify(error.message);
    }
  });
}
attempt("createSecretKey encoding key", () => (crypto.createSecretKey as any)("ab", privateKey).export().toString());
