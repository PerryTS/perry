const subtle = crypto.subtle;
const bytes = (b: ArrayBuffer) => Array.from(new Uint8Array(b)).join(",");

async function report(label: string, run: () => Promise<CryptoKey>) {
  try {
    const key = await run();
    console.log(label, key.type, key.algorithm.name, key.extractable, key.usages.join("|"));
  } catch (e: any) {
    console.log(label, e.name, e.message);
  }
}

const data = new TextEncoder().encode("perry");

const ec = await subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, false, ["sign", "verify"]);
const ecPublic = await subtle.getPublicKey(ec.privateKey, ["verify"]);
const sig = await subtle.sign({ name: "ECDSA", hash: "SHA-256" }, ec.privateKey, data);
console.log("ecdsa verifies", await subtle.verify({ name: "ECDSA", hash: "SHA-256" }, ecPublic, sig, data));
console.log("ecdsa same point", bytes(await subtle.exportKey("raw", ecPublic)) === bytes(await subtle.exportKey("raw", ec.publicKey)));
console.log("ecdsa curve", (ecPublic.algorithm as EcKeyAlgorithm).namedCurve);

const ed = await subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
const edPublic = await subtle.getPublicKey(ed.privateKey, ["verify"]);
console.log("ed25519 same key", bytes(await subtle.exportKey("raw", edPublic)) === bytes(await subtle.exportKey("raw", ed.publicKey)));

const x = await subtle.generateKey({ name: "X25519" }, true, ["deriveBits"]);
const xPublic = await subtle.getPublicKey(x.privateKey, []);
console.log("x25519 same key", bytes(await subtle.exportKey("raw", xPublic)) === bytes(await subtle.exportKey("raw", x.publicKey)));

const rsa = await subtle.generateKey(
  { name: "RSA-OAEP", modulusLength: 1024, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" },
  true,
  ["encrypt", "decrypt"],
);
const rsaPublic = await subtle.getPublicKey(rsa.privateKey, ["encrypt"]);
const sealed = await subtle.encrypt({ name: "RSA-OAEP" }, rsaPublic, data);
console.log("rsa roundtrip", new TextDecoder().decode(await subtle.decrypt({ name: "RSA-OAEP" }, rsa.privateKey, sealed)));
console.log("rsa same spki", bytes(await subtle.exportKey("spki", rsaPublic)) === bytes(await subtle.exportKey("spki", rsa.publicKey)));
const rsaAlgorithm = rsaPublic.algorithm as RsaHashedKeyAlgorithm;
console.log("rsa algorithm", rsaAlgorithm.modulusLength, rsaAlgorithm.hash.name);

const ml = await subtle.generateKey({ name: "ML-DSA-44" }, true, ["sign", "verify"]);
const mlPublic = await subtle.getPublicKey(ml.privateKey, ["verify"]);
console.log("ml-dsa same spki", bytes(await subtle.exportKey("spki", mlPublic)) === bytes(await subtle.exportKey("spki", ml.publicKey)));

await report("ecdh", async () => {
  const pair = await subtle.generateKey({ name: "ECDH", namedCurve: "P-384" }, true, ["deriveBits"]);
  return subtle.getPublicKey(pair.privateKey, []);
});
await report("bad usage", () => subtle.getPublicKey(ec.privateKey, ["sign"]));
await report("public key", () => subtle.getPublicKey(ec.publicKey, ["verify"]));
await report("secret key", async () => {
  const hmac = await subtle.generateKey({ name: "HMAC", hash: "SHA-256" }, true, ["sign"]);
  return subtle.getPublicKey(hmac, ["sign"]);
});
await report("not a key", () => subtle.getPublicKey({} as CryptoKey, []));
await report("no args", () => (subtle.getPublicKey as any)());
await report("set usages", () => subtle.getPublicKey(ec.privateKey, new Set(["verify"]) as any));
await report("unknown usage", () => subtle.getPublicKey(ec.privateKey, ["verify", "bogus"] as any));
await report("string usages", () => subtle.getPublicKey(ec.privateKey, "verify" as any));
let stepped = 0;
const lazyUsages = {
  *[Symbol.iterator]() {
    stepped++;
    yield "bogus";
    stepped++;
    yield "verify";
  },
};
await report("lazy usages", () => subtle.getPublicKey(ec.privateKey, lazyUsages as any));
console.log("stepped", stepped);
