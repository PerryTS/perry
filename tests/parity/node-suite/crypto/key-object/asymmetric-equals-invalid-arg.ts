import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

const { publicKey, privateKey } = crypto.generateKeyPairSync("ed25519");
const secret = crypto.createSecretKey(Buffer.from("Hello World"));

console.log("public.equals(public):", publicKey.equals(publicKey));
console.log("public.equals(private):", publicKey.equals(privateKey));
console.log("public.equals(secret):", publicKey.equals(secret));
for (const other of [Buffer.from("x"), "x", 1, undefined]) {
  try {
    publicKey.equals(other as any);
    console.log("no throw");
  } catch (e: any) {
    console.log(e.name, e.code, e.message);
  }
}
