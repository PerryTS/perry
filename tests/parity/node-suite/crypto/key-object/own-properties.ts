// An asymmetric KeyObject takes properties of its own and has an identity in
// collections.
import crypto from "node:crypto";
import { generateKeyPairSync, createPublicKey, createPrivateKey } from "node:crypto";
import { isDeepStrictEqual } from "node:util";

function show(name: string, run: () => any) {
  try {
    console.log(name, "->", run());
  } catch (e: any) {
    console.log(name, "->", e.name, e.code);
  }
}

const rsa = generateKeyPairSync("rsa", { modulusLength: 2048 });
const ec = generateKeyPairSync("ec", { namedCurve: "P-256" });
const ed = generateKeyPairSync("ed25519");
const x = generateKeyPairSync("x25519");
const pem = { type: "pkcs8", format: "pem" } as const;
const keys: [string, any, any][] = [
  ["rsa public", rsa.publicKey, rsa.privateKey],
  ["rsa private", rsa.privateKey, createPrivateKey(rsa.privateKey.export(pem))],
  ["ec public", ec.publicKey, createPublicKey(ec.privateKey)],
  ["ec private", ec.privateKey, createPrivateKey(ec.privateKey.export(pem))],
  ["ed public", ed.publicKey, createPublicKey(ed.privateKey)],
  ["ed private", ed.privateKey, createPrivateKey(ed.privateKey.export(pem))],
  ["x public", x.publicKey, createPublicKey(x.privateKey)],
  ["x private", x.privateKey, createPrivateKey(x.privateKey.export(pem))],
];

for (const [name, key, other] of keys) {
  show(`${name} typeof`, () => typeof key);
  show(`${name} own property`, () => {
    key.label = "mine";
    key[Symbol.for("s")] = 1;
    const shown = [key.label, key[Symbol.for("s")], "label" in key, Object.hasOwn(key, "label"), Object.hasOwn(key, "type")];
    delete key.label;
    delete key[Symbol.for("s")];
    return [...shown, key.label, "label" in key];
  });
  show(`${name} defined property`, () => {
    Object.defineProperty(key, "hidden", { value: 5, enumerable: false, configurable: true });
    const shown = [key.hidden, Object.getOwnPropertyDescriptor(key, "hidden")!.enumerable];
    delete key.hidden;
    return [...shown, key.hidden];
  });
  show(`${name} map`, () => {
    const map = new Map<any, number>([[key, 1], [other, 2]]);
    return [map.size, map.get(key), map.get(other), new Set([key, key, other]).size];
  });
  show(`${name} weak`, () => {
    const map = new WeakMap<any, string>([[key, "value"]]);
    return [map.get(key), map.has(other), new WeakSet([key]).has(key), new WeakRef(key).deref() === key];
  });
  show(`${name} condition`, () => [!!key, key == null, key ?? "none", key ? 1 : 2].length);
  show(`${name} type`, () => [key.type, key.asymmetricKeyType, key.symmetricKeySize]);
  show(`${name} frozen`, () => [Object.isExtensible(key), Object.isFrozen(key), Object.isSealed(key)]);
}

// The members are getters and methods of the prototypes.
const own = Object.getPrototypeOf(rsa.publicKey);
const shared = Object.getPrototypeOf(own);
for (const [name, key] of keys) {
  show(`${name} getters`, () => ["asymmetricKeyType", "type"].map((member) => {
    for (let p = key; p; p = Object.getPrototypeOf(p)) {
      const found = Object.getOwnPropertyDescriptor(p, member);
      if (found) return `${member} ${typeof found.get} ${typeof found.set} ${found.enumerable} ${found.get!.call(key)}`;
    }
  }));
}
show("one class for all", () => [own === Object.getPrototypeOf(ec.publicKey), own === Object.getPrototypeOf(rsa.privateKey), shared === Object.getPrototypeOf(Object.getPrototypeOf(rsa.privateKey))]);
show("a class without a prototype", () => {
  const key: any = createPublicKey(ed.privateKey);
  Object.setPrototypeOf(key, null);
  const signature = crypto.sign(null, Buffer.from("data"), ed.privateKey);
  return [key.type, crypto.verify(null, Buffer.from("data"), key, signature)];
});
show("deep", () => [isDeepStrictEqual(ec.publicKey, createPublicKey(ec.privateKey)), isDeepStrictEqual(ec.publicKey, ed.publicKey)]);
