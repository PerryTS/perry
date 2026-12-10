// An X25519 SPKI PEM is a KeyObject, so a low-order (all-zero) peer point
// reaches the X25519 paths; both refuse the non-contributory shared secret.
import { createPublicKey, diffieHellman, encapsulate, generateKeyPairSync } from "node:crypto";
const der = Buffer.concat([Buffer.from("302a300506032b656e032100", "hex"), Buffer.alloc(32)]);
const pem = `-----BEGIN PUBLIC KEY-----\n${der.toString("base64")}\n-----END PUBLIC KEY-----\n`;
const { privateKey } = generateKeyPairSync("x25519");
const publicKey = createPublicKey(pem);
for (const [name, run] of [
  ["diffieHellman", () => diffieHellman({ privateKey, publicKey })],
  ["encapsulate", () => encapsulate(publicKey)],
] as const) {
  try { run(); console.log(name, "returned"); } catch (e: any) { console.log(name, e.name, e.code, e.message); }
}
