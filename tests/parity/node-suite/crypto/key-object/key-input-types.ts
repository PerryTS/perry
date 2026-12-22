// Every API that takes a key rejects a value that holds none, by its name.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const pair = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const data = Buffer.from("a");
const uses: [string, (key: any) => unknown][] = [
  ["createPrivateKey", (key) => crypto.createPrivateKey(key).type],
  ["createPublicKey", (key) => crypto.createPublicKey(key).type],
  ["sign", (key) => crypto.sign("sha256", data, key).length > 0],
  ["verify", (key) => crypto.verify("sha256", data, key, data)],
  ["createSign", (key) => crypto.createSign("sha256").update(data).sign(key).length > 0],
  ["createVerify", (key) => crypto.createVerify("sha256").update(data).verify(key, data)],
  ["dh private", (key) => crypto.diffieHellman({ privateKey: key, publicKey: pair.publicKey })],
  ["dh public", (key) => crypto.diffieHellman({ privateKey: pair.privateKey, publicKey: key })],
];

const cipher = { type: "pkcs8", cipher: "aes-256-cbc", passphrase: "right" } as const;
const pem = pair.privateKey.export({ format: "pem", ...cipher }) as string;
const der = pair.privateKey.export({ format: "der", ...cipher });
const plain = pair.privateKey.export({ format: "pem", type: "pkcs8" }) as string;
const keys: [string, any][] = [
  ["number", 1.1],
  ["boolean", true],
  ["{ key: number }", { key: 1.1 }],
  ["{ key: {} }", { key: {} }],
  ["{ key: null }", { key: null }],
  ["{}", {}],
  ["der number", { key: 1.1, format: "der", type: "pkcs8" }],
  ["jwk number", { key: 1.1, format: "jwk" }],
  ["jwk without members", { key: { kty: "RSA" }, format: "jwk" }],
  ["jwk of unknown type", { key: { kty: "none" }, format: "jwk" }],
];
for (const passphrase of [1.1, {}, true, null, "wrong"]) {
  const label = JSON.stringify(passphrase);
  keys.push(["pem passphrase " + label, { key: pem, passphrase }]);
  keys.push(["der passphrase " + label, { key: der, format: "der", type: "pkcs8", passphrase }]);
}
keys.push(["unused passphrase", { key: plain, passphrase: 1.1 }]);

for (const [keyLabel, key] of keys) {
  for (const [use, run] of uses) attempt(use + " " + keyLabel, () => run(key));
}
for (const [use, run] of uses.slice(2)) attempt(use + " text", () => run("no key"));
for (const key of [{ key: pem, passphrase: "right" }, { key: pem, passphrase: Buffer.from("right") }]) {
  attempt("private", () => crypto.createPrivateKey(key).equals(pair.privateKey));
  attempt("public", () => crypto.createPublicKey(key).equals(pair.publicKey));
}

// A JWK input reads only `key` and `format`.
const reads: string[] = [];
const watched = Object.defineProperties({}, Object.fromEntries(
  Object.entries({ key: pair.publicKey.export({ format: "jwk" }), format: "jwk", type: "x", passphrase: 1 })
    .map(([name, value]) => [name, { get() { reads.push(name); return value; } }]),
));
attempt("jwk", () => crypto.createPublicKey(watched as any).type);
console.log(reads.sort().join());
attempt("context", () => crypto.sign("sha256", data, { key: pair.privateKey, context: 1 } as any));

// A refused argument leaves the cipher usable.
const gcm = crypto.createCipheriv("aes-256-gcm", Buffer.alloc(32), Buffer.alloc(12));
attempt("setAAD", () => gcm.setAAD(1 as any));
attempt("final", () => gcm.setAAD(data).final().length);
