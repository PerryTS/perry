// The `length` of the key that deriveKey and generateKey make, and the
// conversion of the `keyUsages` argument, a WebIDL sequence<KeyUsage>.
import { webcrypto } from "node:crypto";

// The ML-KEM steps warn on Node.
(process as any).emitWarning = () => undefined;

const { subtle } = webcrypto as any;

async function show(label: string, run: () => Promise<any>) {
  try {
    const result = await run();
    const key = result.privateKey ?? result.sharedKey ?? result;
    console.log(label, JSON.stringify(key.algorithm), key.usages);
    return key;
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

const secret = new Uint8Array(32).fill(7);
const kdf = (name: string) => subtle.importKey("raw", secret, name, false, ["deriveKey"]);
const pbkdf2 = { name: "PBKDF2", hash: "SHA-256", salt: secret, iterations: 1 };
const hkdf = { name: "HKDF", hash: "SHA-256", salt: secret, info: secret };
const pbkdf2Key = await kdf("PBKDF2");
const hkdfKey = await kdf("HKDF");
const ecdh = { name: "ECDH", namedCurve: "P-256" };
const pair = await subtle.generateKey(ecdh, false, ["deriveKey"]);
const bases: [string, any, any][] = [
  ["PBKDF2", pbkdf2, pbkdf2Key],
  ["HKDF", hkdf, hkdfKey],
  ["ECDH", { name: "ECDH", public: pair.publicKey }, pair.privateKey],
];

const aes = ["AES-GCM", "AES-CBC", "AES-CTR", "AES-KW"];
for (const name of aes) {
  const usages = [name === "AES-KW" ? "wrapKey" : "encrypt"];
  for (const [base, algorithm, key] of bases) {
    const derive = (derived: any) => () => subtle.deriveKey(algorithm, key, derived, true, usages);
    await show(`${base} ${name} without length`, derive({ name }));
    await show(`${base} ${name} undefined`, derive({ name, length: undefined }));
    await show(`${base} ${name} as a string`, derive(name));
    await show(`${base} ${name} 192`, derive({ name, length: 192 }));
    await show(`${base} ${name} "128"`, derive({ name, length: "128" }));
    await show(`${base} ${name} -1`, derive({ name, length: -1 }));
    await show(`${base} ${name} NaN`, derive({ name, length: NaN }));
  }
}
for (const name of [...aes, "AES-OCB"]) {
  const usages = [name === "AES-KW" ? "wrapKey" : "encrypt"];
  await show(`generate ${name} without length`, () => subtle.generateKey({ name }, true, usages));
  await show(`generate ${name} as a string`, () => subtle.generateKey(name, true, usages));
  await show(`generate ${name} "128"`, () => subtle.generateKey({ name, length: "128" }, true, usages));
  await show(`generate ${name} 65536`, () => subtle.generateKey({ name, length: 65536 }, true, usages));
}

for (const length of [undefined, 512, "512", 256.9, -1, 2 ** 32]) {
  await show(`generate HMAC ${length}`, () =>
    subtle.generateKey({ name: "HMAC", hash: "SHA-384", length }, true, ["sign"]));
}

// An HMAC key without a length has the block size of its hash.
for (const hash of ["SHA-1", "SHA-256", "SHA-384", "SHA-512"]) {
  for (const length of [undefined, 256, 512, 2048]) {
    for (const [base, algorithm, key] of bases.slice(0, 2)) {
      const derived = await show(`${base} HMAC ${hash} ${length}`, () =>
        subtle.deriveKey(algorithm, key, { name: "HMAC", hash, length }, true, ["sign"]));
      console.log(Buffer.from(await subtle.exportKey("raw", derived)).toString("hex"));
    }
  }
}

const usageLists: [string, any][] = [
  ["a Set", new Set(["sign", "verify"])],
  ["a generator", (function* () { yield "sign"; })()],
  ["repeated", ["sign", "sign"]],
  ["boxed string", [new String("sign")]],
  ["object with toString", [{ toString: () => "sign" }]],
  ["unknown", ["sign", "nope"]],
  ["other case", ["Sign"]],
  ["a number", [1]],
  ["a symbol", [Symbol("sign")]],
  ["a hole", [, "sign"]],
  ["undefined", undefined],
  ["null", null],
  ["a string", "sign"],
  ["an object", {}],
  ["a class", class { static *[Symbol.iterator]() { yield "sign"; } }],
  ["a class without an iterator", class {}],
  ["an iterator that throws", { [Symbol.iterator]() { throw new RangeError("mine"); } }],
];
// A generator is read once, so each method gets its own list.
const list = (index: number) =>
  usageLists[index][0] === "a generator" ? (function* () { yield "sign"; })() : usageLists[index][1];

const hmac = { name: "HMAC", hash: "SHA-256" };
const wrapping = await subtle.importKey("raw", secret, "AES-KW", false, ["wrapKey", "unwrapKey"]);
const wrapped = await subtle.wrapKey(
  "raw",
  await subtle.importKey("raw", secret, hmac, true, ["sign"]),
  wrapping,
  "AES-KW",
);
const kem = await subtle.generateKey("ML-KEM-512", true, ["encapsulateKey", "decapsulateKey"]);
const sealed = await subtle.encapsulateKey("ML-KEM-512", kem.publicKey, hmac, true, ["sign"]);
for (let index = 0; index < usageLists.length; index++) {
  const label = usageLists[index][0];
  await show(`generateKey ${label}`, () => subtle.generateKey(hmac, true, list(index)));
  await show(`generateKey pair ${label}`, () => subtle.generateKey("Ed25519", true, list(index)));
  await show(`importKey ${label}`, () => subtle.importKey("raw", secret, hmac, true, list(index)));
  await show(`deriveKey ${label}`, () =>
    subtle.deriveKey(pbkdf2, pbkdf2Key, hmac, true, list(index)));
  await show(`unwrapKey ${label}`, () =>
    subtle.unwrapKey("raw", wrapped, wrapping, "AES-KW", hmac, true, list(index)));
  await show(`encapsulateKey ${label}`, () =>
    subtle.encapsulateKey("ML-KEM-512", kem.publicKey, hmac, true, list(index)));
  await show(`decapsulateKey ${label}`, () =>
    subtle.decapsulateKey("ML-KEM-512", kem.privateKey, sealed.ciphertext, hmac, true, list(index)));
}
