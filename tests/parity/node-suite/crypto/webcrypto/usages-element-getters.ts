// A getter on an element of a usages array allocates enough to collect, so the
// array has to survive the read of its own elements.
import { generateKeyPairSync, webcrypto } from "node:crypto";

// The ML-KEM steps warn on Node.
(process as any).emitWarning = () => undefined;

const { subtle } = webcrypto as any;

function churn() {
  let kept: object[] = [];
  for (let round = 0; round < 60; round++) {
    kept = [];
    for (let i = 0; i < 20000; i++) kept.push({ i, round });
  }
  return kept.length;
}

function lazy(...names: string[]) {
  const usages: string[] = [];
  names.forEach((name, index) => {
    Object.defineProperty(usages, index, {
      enumerable: true,
      configurable: true,
      get() {
        churn();
        return name;
      },
    });
  });
  return usages;
}

async function show(label: string, run: () => Promise<unknown>) {
  try {
    console.log(label, JSON.stringify(await run()));
  } catch (error: any) {
    console.log(label, "rejects", error.name, error.message);
  }
}

const secret = new Uint8Array(32).fill(7);
const hmac = { name: "HMAC", hash: "SHA-256" };

for (let call = 0; call < 4; call++) {
  await show("generateKey", async () => {
    const key = await subtle.generateKey(hmac, true, lazy("sign", "verify"));
    return key.usages;
  });
}
await show("generateKey pair", async () => {
  const pair = await subtle.generateKey("Ed25519", true, lazy("sign", "verify"));
  return [pair.privateKey.usages, pair.publicKey.usages];
});
await show("importKey", async () => {
  const key = await subtle.importKey("raw", secret, hmac, true, lazy("sign", "verify"));
  return key.usages;
});
await show("importKey key_ops", async () => {
  const pair = await subtle.generateKey("ML-KEM-512", true, ["encapsulateKey", "decapsulateKey"]);
  const jwk = await subtle.exportKey("jwk", pair.privateKey);
  jwk.key_ops = lazy("decapsulateKey", "decapsulateBits");
  const key = await subtle.importKey("jwk", jwk, "ML-KEM-512", true, ["decapsulateKey"]);
  return key.usages;
});
await show("deriveKey", async () => {
  const base = await subtle.importKey("raw", secret, "HKDF", false, ["deriveKey"]);
  const algorithm = { name: "HKDF", hash: "SHA-256", salt: secret, info: secret };
  const derived = { name: "AES-GCM", length: 256 };
  const key = await subtle.deriveKey(algorithm, base, derived, true, lazy("encrypt", "decrypt"));
  return key.usages;
});
await show("unwrapKey", async () => {
  const wrapping = await subtle.importKey("raw", secret, "AES-KW", false, ["wrapKey", "unwrapKey"]);
  const key = await subtle.importKey("raw", secret, "AES-CBC", true, ["encrypt"]);
  const wrapped = await subtle.wrapKey("raw", key, wrapping, "AES-KW");
  const usages = lazy("encrypt", "decrypt");
  return (await subtle.unwrapKey("raw", wrapped, wrapping, "AES-KW", "AES-CBC", true, usages))
    .usages;
});
await show("encapsulateKey", async () => {
  const pair = await subtle.generateKey("ML-KEM-768", true, ["encapsulateKey", "decapsulateKey"]);
  const sealed = await subtle.encapsulateKey(
    "ML-KEM-768",
    pair.publicKey,
    hmac,
    true,
    lazy("sign", "verify"),
  );
  const opened = await subtle.decapsulateKey(
    "ML-KEM-768",
    pair.privateKey,
    sealed.ciphertext,
    hmac,
    true,
    lazy("sign", "verify"),
  );
  return [sealed.sharedKey.usages, opened.usages];
});
await show("getPublicKey", async () => {
  const pair = await subtle.generateKey("Ed25519", true, ["sign", "verify"]);
  return (await subtle.getPublicKey(pair.privateKey, lazy("verify", "verify"))).usages;
});
await show("toCryptoKey", async () => {
  const { publicKey } = generateKeyPairSync("ed25519") as any;
  return publicKey.toCryptoKey("Ed25519", true, lazy("verify", "verify")).usages;
});
