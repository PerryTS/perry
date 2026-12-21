import * as crypto from "node:crypto";

// Every listed digest must be accepted by createHash; Perry lists a subset of
// Node's, so only membership-independent facts are printed.
const hashes = crypto.getHashes();
const rejected = hashes.filter((h) => {
  try {
    // An XOF without outputLength draws a Node deprecation warning.
    crypto.createHash(h, h.startsWith("shake") ? { outputLength: 8 } : undefined);
    return false;
  } catch {
    return true;
  }
});
console.log("createHash rejects a listed hash:", JSON.stringify(rejected));

for (const plain of ["md5", "sha1", "sha224", "sha256", "sha384", "sha512"]) {
  const alias = "RSA-" + plain.toUpperCase();
  const hash = crypto.createHash(alias).update("abc").digest("hex") === crypto.createHash(plain).update("abc").digest("hex");
  const hmac =
    crypto.createHmac(alias, "k").update("abc").digest("hex") === crypto.createHmac(plain, "k").update("abc").digest("hex");
  console.log(alias, "hash:", hash, "hmac:", hmac);
}

const curves = crypto.getCurves();
console.log("curves has X25519:", curves.includes("X25519"), "X448:", curves.includes("X448"));
console.log("curves sorted:", curves.every((v, i) => i === 0 || curves[i - 1] <= v));
