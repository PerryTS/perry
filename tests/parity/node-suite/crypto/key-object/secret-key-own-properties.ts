// A secret KeyObject and a CryptoKey take properties of their own and have an
// identity in collections. toCryptoKey applies its algorithm and its usages.
import { createSecretKey, generateKeyPairSync, webcrypto } from "node:crypto";

async function show(name: string, run: () => any) {
  try {
    console.log(name, "->", await run());
  } catch (e: any) {
    console.log(name, "->", e.name, e.code);
  }
}

const { subtle } = webcrypto;
const bytes = Buffer.alloc(16, 1);
const hmac = { name: "HMAC", hash: "SHA-256" };
const aes = await subtle.generateKey({ name: "AES-GCM", length: 128 }, true, ["encrypt", "decrypt"]);
const pair = await subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
const keys: [string, any, any][] = [
  ["secret KeyObject", createSecretKey(bytes), createSecretKey(bytes)],
  ["AES CryptoKey", aes, await subtle.generateKey({ name: "AES-GCM", length: 128 }, true, ["encrypt"])],
  ["HMAC CryptoKey", await subtle.importKey("raw", bytes, hmac, true, ["sign"]), await subtle.importKey("raw", bytes, hmac, false, ["sign"])],
  ["private CryptoKey", pair.privateKey, pair.publicKey],
];

for (const [name, key, other] of keys) {
  await show(`${name} own property`, () => {
    key.label = "mine";
    key[Symbol.for("s")] = 1;
    const shown = [key.label, key[Symbol.for("s")], "label" in key, Object.hasOwn(key, "label"), Object.hasOwn(key, "type")];
    delete key.label;
    delete key[Symbol.for("s")];
    return [...shown, key.label, "label" in key];
  });
  await show(`${name} defined property`, () => {
    Object.defineProperty(key, "hidden", { value: 5, enumerable: false, configurable: true });
    const shown = [key.hidden, Object.getOwnPropertyDescriptor(key, "hidden")!.enumerable];
    delete key.hidden;
    return [...shown, key.hidden];
  });
  await show(`${name} map`, () => {
    const map = new Map<any, number>([[key, 1], [other, 2]]);
    return [map.size, map.get(key), map.get(other), new Set([key, key, other]).size];
  });
  await show(`${name} weak`, () => {
    const map = new WeakMap<any, string>([[key, "value"]]);
    return [map.get(key), map.has(other), new WeakSet([key]).has(key), new WeakRef(key).deref() === key];
  });
  await show(`${name} frozen`, () => [Object.isExtensible(key), Object.isFrozen(key), Object.isSealed(key)]);
}

const shape = (key: any) => [key.type, key.extractable, key.algorithm.name, key.algorithm.length, key.usages.join()];
const secret: any = createSecretKey(bytes);
await show("toCryptoKey AES-GCM", () => shape(secret.toCryptoKey("AES-GCM", true, ["encrypt"])));
await show("toCryptoKey HMAC", () => shape(secret.toCryptoKey(hmac, true, ["verify", "sign"])));
await show("toCryptoKey wrong usage", () => shape(secret.toCryptoKey("AES-GCM", true, ["sign"])));
await show("toCryptoKey no usage", () => shape(secret.toCryptoKey("AES-GCM", true, [])));
const { privateKey, publicKey }: any = generateKeyPairSync("ec", { namedCurve: "P-256" });
await show("toCryptoKey private", () => shape(privateKey.toCryptoKey({ name: "ECDSA", namedCurve: "P-256" }, false, ["sign"])));
await show("toCryptoKey public", () => shape(publicKey.toCryptoKey({ name: "ECDH", namedCurve: "P-256" }, true, [])));
await show("toCryptoKey other curve", () => shape(publicKey.toCryptoKey({ name: "ECDSA", namedCurve: "P-384" }, true, ["verify"])));
