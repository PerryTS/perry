// `context` in the key argument of crypto.sign and crypto.verify. Ed25519 signs
// with it as Ed25519ctx (RFC 8032), ML-DSA with its own context string. A key
// that has no such form refuses it, and an empty context is none.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

const data = Buffer.from("payload");
const a = Buffer.from("a");
const b = Buffer.from("b");

function attempt(label: string, run: () => unknown): void {
  try {
    const value = run();
    console.log(label, Buffer.isBuffer(value) ? "signature" : value);
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

// RFC 8032, section 7.2: secret key, public key, message, context, signature.
const secret = "0305334e381af78f141cb666f6199f57bc3495335a256a95bd2a55bf546663f6";
const open = "dfc9425e4f968f7f0c29f0259cf5f9aed6851c2bb4ad8bfb860cfee0ab248292";
const vectors = [
  [secret, open, "f726936d19c800494e3fdaff20b276a8", "foo",
    "55a4cc2f70a54e04288c5f4cd1e45a7bb520b36292911876cada7323198dd87a8b36950b95130022907a7fb7c4e9b2d5f6cca685a587b4b21f4b888e4e7edb0d"],
  [secret, open, "f726936d19c800494e3fdaff20b276a8", "bar",
    "fc60d5872fc46b3aa69f8b5b4351d5808f92bcc044606db097abab6dbcb1aee3216c48e8b3b66431b5b186d1d28f8ee15a5ca2df6668346291c2043d4eb3e90d"],
  [secret, open, "508e9e6882b979fea900f62adceaca35", "foo",
    "8b70c1cc8310e1de20ac53ce28ae6e7207f33c3295e03bb5c0732a1d20dc64908922a8b052cf99b7c4fe107a5abb5b2c4085ae75890d02df26269d8945f84b0b"],
  ["ab9c2853ce297ddab85c993b3ae14bcad39b2c682beabc27d6d4eb20711d6560",
    "0f1d1274943b91415889152e893d80e93275a1fc0b65fd71b4b0dda10ad7d772", "f726936d19c800494e3fdaff20b276a8", "foo",
    "21655b5f1aa965996b3f97b3c849eafba922a0a62992f73b3d1b73106a84ad85e9b86a7b6005ea868337ff2d20a7f5fbd4cd10b0be49a68da2b2e0dc0ad8960f"],
];
const url = (hex: string) => Buffer.from(hex, "hex").toString("base64url");
for (const [d, x, message, text, signature] of vectors) {
  const jwk = { kty: "OKP", crv: "Ed25519", d: url(d), x: url(x) };
  const key = crypto.createPrivateKey({ key: jwk, format: "jwk" });
  const context = Buffer.from(text);
  const bytes = Buffer.from(message, "hex");
  const made = crypto.sign(null, bytes, { key, context } as any);
  console.log("rfc 8032", text, made.toString("hex") === signature,
    crypto.verify(null, bytes, { key: crypto.createPublicKey(key), context } as any, Buffer.from(signature, "hex")));
}

// The exact bytes for contexts of every length class, with a fixed key.
const fixed = crypto.createPrivateKey({ key: { kty: "OKP", crv: "Ed25519", d: url(secret), x: url(open) }, format: "jwk" });
for (const length of [0, 1, 2, 63, 64, 65, 128, 254, 255]) {
  const context = Buffer.alloc(length, length);
  console.log("length", length, crypto.sign(null, data, { key: fixed, context } as any).toString("hex"));
}
const view = new DataView(new Uint8Array([9, 97, 9]).buffer, 1, 1);
console.log("view", crypto.verify(null, data, { key: fixed, context: view } as any, crypto.sign(null, data, { key: fixed, context: a } as any)));

// A detached context is empty.
const detached = () => {
  const bytes = new Uint8Array([97]);
  structuredClone(bytes.buffer, { transfer: [bytes.buffer] });
  return bytes;
};

const pairs: Record<string, any> = {
  ed25519: crypto.generateKeyPairSync("ed25519"),
  "ml-dsa-44": crypto.generateKeyPairSync("ml-dsa-44" as any),
  ec: crypto.generateKeyPairSync("ec", { namedCurve: "P-256" }),
  rsa: crypto.generateKeyPairSync("rsa", { modulusLength: 2048 }),
  x25519: crypto.generateKeyPairSync("x25519"),
  "ml-kem-512": crypto.generateKeyPairSync("ml-kem-512" as any),
};
const contexts: Record<string, any> = {
  none: undefined, empty: Buffer.alloc(0), a, b, "255 bytes": Buffer.alloc(255), "256 bytes": Buffer.alloc(256),
  detached: detached(), null: null, string: "a", ArrayBuffer: new ArrayBuffer(1),
};
for (const [type, { privateKey, publicKey }] of Object.entries(pairs)) {
  const signatures: Record<string, any> = {};
  for (const made of ["none", "a"]) {
    try {
      signatures[made] = crypto.sign(null, data, { key: privateKey, context: contexts[made] } as any);
    } catch {
      // Printed below.
    }
  }
  for (const [name, context] of Object.entries(contexts)) {
    attempt(`${type} sign ${name}`, () => crypto.sign(null, data, { key: privateKey, context } as any));
    for (const [made, signature] of Object.entries(signatures)) {
      attempt(`${type} made with ${made}, verify ${name}`, () => crypto.verify(null, data, { key: publicKey, context } as any, signature));
    }
    attempt(`${type} short signature, verify ${name}`, () => crypto.verify(null, data, { key: publicKey, context } as any, Buffer.alloc(3)));
    // With a context, a key that signs the message itself takes any known digest.
    attempt(`${type} sha256 sign ${name}`, () => crypto.sign("sha256", data, { key: privateKey, context } as any));
    attempt(`${type} unknown digest ${name}`, () => crypto.sign("nope", data, { key: privateKey, context } as any));
  }
}
attempt("sha256 with a context", () => crypto.verify("sha256", data, { key: fixed, context: a } as any,
  crypto.sign(null, data, { key: fixed, context: a } as any)));

// The identity as the key.
const identity = Buffer.alloc(32);
identity[0] = 1;
const weak = crypto.createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: identity.toString("base64url") }, format: "jwk" });
attempt("low order key", () => crypto.verify(null, data, { key: weak, context: a } as any, Buffer.concat([identity, Buffer.alloc(32)])));

// createSign and createVerify have no context.
const streamed = crypto.createSign("sha256").update(data).sign({ key: pairs.rsa.privateKey, context: a } as any);
attempt("createVerify", () => crypto.createVerify("sha256").update(data).verify({ key: pairs.rsa.publicKey, context: b } as any, streamed));

const settle = (label: string, start: (done: (error: any, value: any) => void) => void) =>
  new Promise<void>((resolve) => {
    try {
      start((error, value) => {
        console.log(label, error ? `${error.name} ${error.code} ${error.message}` : Buffer.isBuffer(value) ? "signature" : value);
        resolve();
      });
    } catch (error: any) {
      console.log(label, "threw", error.name, error.code, error.message);
      resolve();
    }
  });
for (const type of ["ed25519", "ml-dsa-44", "ec", "rsa"]) {
  const { privateKey, publicKey } = pairs[type];
  const plain = crypto.sign(null, data, privateKey);
  for (const name of ["empty", "a", "256 bytes"]) {
    const context = contexts[name];
    await settle(`${type} callback sign ${name}`, (done) => crypto.sign(null, data, { key: privateKey, context } as any, done));
    await settle(`${type} callback verify ${name}`, (done) => crypto.verify(null, data, { key: publicKey, context } as any, plain, done));
  }
}
