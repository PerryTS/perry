// PKCS#8 of ML-KEM / ML-DSA with the seed and the expanded key, the form that
// OpenSSL writes. The two must match.
import { createPrivateKey, createPublicKey, sign, verify, webcrypto } from "node:crypto";
import { readFileSync } from "node:fs";

(process as any).emitWarning = () => undefined;
const { subtle } = webcrypto;
const keys: Record<string, string> = JSON.parse(
  readFileSync(new URL("../fixtures/pkcs8-seed-and-expanded.json", import.meta.url), "utf8"),
);

async function read(name: string, der: Buffer) {
  const usages = [name.startsWith("ML-KEM") ? "decapsulateBits" : "sign"];
  try {
    const key = await subtle.importKey("pkcs8", der, { name } as any, true, usages as any);
    return Buffer.from(await subtle.exportKey("pkcs8", key)).toString("hex");
  } catch (error: any) {
    return error.name + ": " + error.message;
  }
}

function object(der: Buffer) {
  try {
    const key = createPrivateKey({ key: der, format: "der", type: "pkcs8" });
    return [key.asymmetricKeyType, (key.export({ format: "der", type: "pkcs8" }) as Buffer).length];
  } catch {
    return "refused";
  }
}

for (const [name, text] of Object.entries(keys)) {
  const der = Buffer.from(text, "base64");
  console.log(name, der.length, await read(name, der), object(der));
  // The seed starts after two SEQUENCE headers, the algorithm and three more.
  const seed = name.startsWith("ML-KEM") ? 64 : 32;
  const at = der.indexOf(Buffer.from([0x04, seed])) + 2;
  for (const [what, index] of [["seed", at], ["expanded", at + seed + 4], ["last", der.length - 1]] as const) {
    const wrong = Buffer.from(der);
    wrong[index] ^= 1;
    console.log(" ", what, "changed:", await read(name, wrong), object(wrong));
  }
  const other = name === "ML-KEM-512" ? "ML-KEM-768" : "ML-KEM-512";
  console.log("  as", other, await read(other, der));
}

const key = createPrivateKey({ key: Buffer.from(keys["ML-DSA-44"], "base64"), format: "der", type: "pkcs8" });
const signature = sign(null, Buffer.from("m"), key);
console.log(signature.length, verify(null, Buffer.from("m"), createPublicKey(key), signature));
