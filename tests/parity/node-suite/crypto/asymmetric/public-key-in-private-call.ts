// privateDecrypt and privateEncrypt read a public key, and then miss its
// private part: a wrong option or wrong data is reported first.
import * as crypto from "node:crypto";

const api = crypto as any;
const { publicKey, privateKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const spki = publicKey.export({ type: "spki", format: "pem" }) as string;
const pkcs1 = publicKey.export({ type: "pkcs1", format: "pem" }) as string;
const pem = (type: any, options: any = {}) =>
  api.generateKeyPairSync(type, options).publicKey.export({ type: "spki", format: "pem" });
const data = Buffer.from("data");
function attempt(label: string, run: () => any): void {
  try {
    console.log(label, "ok", run().length);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

for (const name of ["privateDecrypt", "privateEncrypt"]) {
  const call = api[name];
  for (const [label, key] of [["spki", spki], ["pkcs1", pkcs1], ["text before", "text\n" + spki]]) {
    attempt(`${name} ${label}`, () => call(key, data));
    attempt(`${name} {${label}}`, () => call({ key }, data));
  }
  for (const padding of [1, 3, 4, 9]) {
    for (const [label, bytes] of [
      ["short", data], ["empty", Buffer.alloc(0)], ["117", Buffer.alloc(117, 1)], ["118", Buffer.alloc(118, 1)],
      ["full", Buffer.alloc(128, 1)], ["above the modulus", Buffer.alloc(128, 255)], ["long", Buffer.alloc(129, 1)],
    ] as [string, Buffer][]) {
      attempt(`${name} padding ${padding} ${label}`, () => call({ key: spki, padding }, bytes));
    }
  }
  attempt(`${name} digest`, () => call({ key: spki, oaepHash: "nope" }, data));
  attempt(`${name} no key`, () => call("no key", data));
  attempt(`${name} KeyObject`, () => call(publicKey, data));
  attempt(`${name} x25519`, () => call(pem("x25519"), data));
}
attempt("privateDecrypt ec", () => api.privateDecrypt(pem("ec", { namedCurve: "P-256" }), data));
attempt("privateDecrypt ed25519", () => api.privateDecrypt(pem("ed25519"), data));
console.log(crypto.publicDecrypt(spki, crypto.privateEncrypt(privateKey, data)).toString());
