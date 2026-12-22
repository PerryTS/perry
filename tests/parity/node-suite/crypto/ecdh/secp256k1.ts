import * as crypto from "node:crypto";

const alice = crypto.createECDH("secp256k1");
const bob = crypto.createECDH("secp256k1");
alice.setPrivateKey("01".repeat(32), "hex");
bob.setPrivateKey("02".repeat(32), "hex");

for (const format of ["compressed", "uncompressed", "hybrid"] as const) {
  const point = alice.getPublicKey("hex", format);
  console.log(format, point);
  console.log("secret", bob.computeSecret(point, "hex", "hex"));
  console.log("converted", crypto.ECDH.convertKey(point, "secp256k1", "hex", "hex", "compressed"));
}
console.log("agree", alice.computeSecret(bob.getPublicKey(), undefined, "hex"));

const fresh = crypto.createECDH("secp256k1");
console.log("generated", fresh.generateKeys().length, fresh.getPublicKey(null, "compressed").length);

const order = "fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141";
const p256 = crypto.createECDH("prime256v1");
const offCurve = p256.generateKeys();
for (const [label, run] of [
  ["order", () => fresh.setPrivateKey(order, "hex")],
  ["zero", () => fresh.setPrivateKey("00", "hex")],
  ["off curve", () => fresh.computeSecret(offCurve)],
  ["name", () => crypto.createECDH("SECP256K1")],
] as [string, () => unknown][]) {
  try {
    run();
    console.log(label, "accepted");
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}
