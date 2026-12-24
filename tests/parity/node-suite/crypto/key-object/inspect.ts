// KeyObjects and CryptoKeys below the depth util.inspect shows, in number formats, and the parts a CryptoKey names.
import * as crypto from "node:crypto";
import * as util from "node:util";
const { subtle } = crypto.webcrypto, bytes = new Uint8Array(32).fill(7);
const ec = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" }), ed = crypto.generateKeyPairSync("ed25519");
const rsa: any = await subtle.generateKey({ name: "RSA-PSS", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-512" }, false, ["sign", "verify"]);
const cryptoKeys: Record<string, any> = {
  hmac: await subtle.importKey("raw", bytes, { name: "HMAC", hash: "SHA-256" }, true, ["sign", "verify"]),
  aes: await subtle.importKey("raw", bytes, "AES-GCM", true, ["encrypt", "decrypt"]),
  rsa: rsa.publicKey,
};
const keys: Record<string, any> = { secret: crypto.createSecretKey(bytes), "ec public": ec.publicKey, "ec private": ec.privateKey, "ed public": ed.publicKey, "ed private": ed.privateKey, ...cryptoKeys };
for (const [name, k] of Object.entries(keys)) {
  console.log(name, util.inspect({ a: { b: { c: { k } } } }), util.inspect([[{ k }]], { depth: 1 }));
  console.log(name, util.format("%c|", k));
}
for (const [name, k] of Object.entries(cryptoKeys)) {
  console.log(name, util.inspect(k.algorithm), Object.keys(k.algorithm), JSON.stringify(k.algorithm.hash));
  console.log(name, util.inspect({ algorithm: k.algorithm }, { depth: 1 }), util.inspect(k.usages), k.type, k.extractable);
}
