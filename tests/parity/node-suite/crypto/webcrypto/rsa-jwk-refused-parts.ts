// An RSA JWK with more primes (`oth`), or with a CRT number longer than the
// modulus, is no key. `oth` is converted as WebIDL does.
import * as crypto from "node:crypto";

const { publicKey, privateKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const secret: any = privateKey.export({ format: "jwk" });
const open: any = publicKey.export({ format: "jwk" });
const algorithm = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" };
const show = async (name: string, call: () => unknown) => {
  try {
    console.log(name, await call());
  } catch (e: any) {
    console.log(name, e.name, e.code, e.message);
  }
};
const load = async (jwk: any, usages: any = ["sign"]) => (await crypto.subtle.importKey("jwk", jwk, algorithm, true, usages)).type;

const more: [string, any][] = [
  ["[]", []], ["[{}]", [{}]], ["[null]", [null]], ["a prime", [{ r: "AQAB", d: "AQAB", t: "AQAB" }]],
  ["a Set", new Set()], ["undefined", undefined], ["null", null], ["1", 1], ["text", "x"], ["{}", {}],
  ["[1]", [1]], ["[text]", ["a"]], ["[symbol]", [{ r: Symbol("s") }]],
];
for (const [name, oth] of more) {
  await show("oth " + name, () => load({ ...secret, oth }));
  await show("public oth " + name, () => load({ ...open, oth }, ["verify"]));
}
await show("oth and use", () => load({ ...secret, use: "enc", oth: [] }));
await show("oth and kty", () => load({ ...secret, kty: "EC", oth: [] }));

const zeros = (text: string) => Buffer.concat([Buffer.alloc(200), Buffer.from(text, "base64url")]).toString("base64url");
const long = Buffer.concat([Buffer.from([1]), Buffer.alloc(128)]).toString("base64url");
const full = Buffer.alloc(128, 255).toString("base64url");
for (const part of ["dp", "dq", "qi"]) {
  for (const [name, text] of [["long", long], ["full", full], ["zeros", zeros(secret[part])]]) {
    const jwk = { ...secret, [part]: text };
    await show(`${part} ${name}`, () => load(jwk));
    await show(`${part} ${name} private`, () => crypto.createPrivateKey({ key: jwk, format: "jwk" }).asymmetricKeyType);
    await show(`${part} ${name} public`, () => crypto.createPublicKey({ key: jwk, format: "jwk" }).asymmetricKeyType);
  }
}
