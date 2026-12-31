// The numbers of an RSA JWK are read as `Buffer.from(text, "base64")` reads them:
// padding, the standard alphabet, white space and other characters are accepted.
import { createPrivateKey, createPublicKey, generateKeyPairSync, webcrypto } from "node:crypto";

const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 1024 });
const jwk: any = privateKey.export({ format: "jwk" });
const members = ["n", "e", "d", "p", "q", "dp", "dq", "qi"];
const bytes = (text: string) => Buffer.from(text, "base64url");
const spellings: Record<string, (text: string) => string> = {
  "base64url": (text) => text,
  "base64": (text) => bytes(text).toString("base64"),
  "base64url with padding": (text) => text + "=".repeat((4 - (text.length % 4)) % 4),
  "zeros in front": (text) => Buffer.concat([Buffer.alloc(3), bytes(text)]).toString("base64url"),
  "white space": (text) => ` ${text.slice(0, 2)}\n${text.slice(2)}\t`,
  "other characters": (text) => `${text.slice(0, 2)}*${text.slice(2)}!`,
  "a lone surrogate": (text) => `${text.slice(0, 2)}\ud800${text.slice(2)}`,
};
for (const [name, spell] of Object.entries(spellings)) {
  const key = { ...jwk };
  for (const member of members) key[member] = spell(jwk[member]);
  const publicOnly = { kty: "RSA", n: key.n, e: key.e };
  try {
    console.log(name, createPrivateKey({ key, format: "jwk" }).equals(privateKey));
    console.log(name, createPublicKey({ key, format: "jwk" }).equals(publicKey), createPublicKey({ key: publicOnly, format: "jwk" }).equals(publicKey));
    console.log(name, createPublicKey({ key: publicOnly, format: "jwk" }).export({ format: "jwk" }).n === jwk.n);
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
  try {
    const imported = await webcrypto.subtle.importKey("jwk", key, { name: "RSA-PSS", hash: "SHA-256" }, true, ["sign"]);
    const again: any = await webcrypto.subtle.exportKey("jwk", imported);
    console.log(name, "importKey", again.n === jwk.n, again.d === jwk.d);
  } catch (error: any) {
    console.log(name, "importKey", error.name);
  }
}
