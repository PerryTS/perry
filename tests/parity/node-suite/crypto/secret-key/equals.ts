import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

const a = crypto.createSecretKey(Buffer.from("Hello World"));
const b = crypto.createSecretKey(Buffer.from("Hello World"));
const c = crypto.createSecretKey(Buffer.from("Hello Perry"));
const { publicKey } = crypto.generateKeyPairSync("ed25519");

console.log("equal bytes:", a.equals(b));
console.log("different bytes:", a.equals(c));
console.log("different key type:", a.equals(publicKey));
for (const other of [Buffer.from("Hello World"), "Hello World", 1, undefined]) {
  try {
    a.equals(other as any);
    console.log("no throw");
  } catch (e: any) {
    console.log(e.name, e.code, e.message);
  }
}
