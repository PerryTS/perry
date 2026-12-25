// The data of a SubtleCrypto method and the byte members of its algorithm are
// ArrayBuffers or views of one
import { webcrypto } from "node:crypto";

const { subtle } = webcrypto;
const bytes = new Uint8Array([1, 2, 3, 4]);

async function shown(name: string, f: () => Promise<any>) {
  try {
    const result = await f();
    console.log(name, typeof result === "boolean" ? result : Buffer.from(result).toString("hex"));
  } catch (e: any) {
    console.log(name, e.name, e.code, e.message);
  }
}

async function main() {
  const algorithm = { name: "HMAC", hash: "SHA-256" };
  const hmac = await subtle.importKey("raw", new Uint8Array(32), algorithm, true, ["sign", "verify"]);
  const aes = await subtle.importKey("raw", new Uint8Array(16), "AES-GCM", true, [
    "encrypt",
    "decrypt",
    "unwrapKey",
  ]);
  const gcm = { name: "AES-GCM", iv: new Uint8Array(12) };
  const signature = await subtle.sign("HMAC", hmac, bytes);
  const values: [string, any][] = [
    ["object", {}],
    ["object with length", { length: 2, 0: 1, 1: 2 }],
    ["array", [1, 2, 3]],
    ["short string", "abc"],
    ["string", "a string that is longer"],
    ["empty string", ""],
    ["number", 5],
    ["boolean", true],
    ["null", null],
    ["undefined", undefined],
    ["date", new Date(0)],
    ["function", () => 1],
    ["map", new Map()],
    ["ArrayBuffer", bytes.slice().buffer],
    ["empty ArrayBuffer", new ArrayBuffer(0)],
    ["Uint8Array", bytes],
    ["Uint16Array", new Uint16Array([1, 2])],
    ["DataView", new DataView(bytes.buffer, 1, 2)],
    ["Buffer", Buffer.from("abc")],
  ];
  for (const [name, value] of values) {
    await shown(name + ", digest", () => subtle.digest("SHA-256", value));
    await shown(name + ", sign", () => subtle.sign("HMAC", hmac, value));
    await shown(name + ", verify", () => subtle.verify("HMAC", hmac, signature, value));
    await shown(name + ", signature", () => subtle.verify("HMAC", hmac, value, bytes));
    await shown(name + ", encrypt", () => subtle.encrypt(gcm, aes, value));
    if (!ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer)) {
      await shown(name + ", decrypt", () => subtle.decrypt(gcm, aes, value));
      await shown(name + ", unwrapKey", () =>
        subtle.unwrapKey("raw", value, aes, gcm, "AES-GCM", true, ["encrypt"]));
      await shown(name + ", importKey", () =>
        subtle.importKey("raw", value, algorithm, true, ["sign"]).then(() => bytes));
    }
  }

  // The byte members of an algorithm follow the same rule.
  const hkdf = await subtle.importKey("raw", bytes, "HKDF", false, ["deriveBits"]);
  const pbkdf2 = await subtle.importKey("raw", bytes, "PBKDF2", false, ["deriveBits"]);
  const hash = "SHA-256";
  for (const [name, value] of [["string", "0123456789ab"], ["bytes", new Uint8Array(12)]] as [string, any][]) {
    await shown(name + ", iv", () => subtle.encrypt({ name: "AES-GCM", iv: value }, aes, bytes));
    await shown(name + ", additionalData", () =>
      subtle.encrypt({ ...gcm, additionalData: value }, aes, bytes));
    await shown(name + ", HKDF salt", () =>
      subtle.deriveBits({ name: "HKDF", hash, salt: value, info: bytes }, hkdf, 128));
    await shown(name + ", HKDF info", () =>
      subtle.deriveBits({ name: "HKDF", hash, salt: bytes, info: value }, hkdf, 128));
    await shown(name + ", PBKDF2 salt", () =>
      subtle.deriveBits({ name: "PBKDF2", hash, salt: value, iterations: 2 }, pbkdf2, 128));
  }
}

main();
