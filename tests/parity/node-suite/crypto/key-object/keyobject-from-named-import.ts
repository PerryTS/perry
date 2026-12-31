// `KeyObject.from()` works in a program that uses nothing else of node:crypto.
import { KeyObject } from "node:crypto";

const key = await globalThis.crypto.subtle.importKey("raw", new Uint8Array([1, 2, 3, 4]), { name: "HMAC", hash: "SHA-256" }, true, ["sign"]);
const keyObject = KeyObject.from(key);
console.log(keyObject.type, keyObject.symmetricKeySize, keyObject.export().toString("hex"));
console.log(typeof KeyObject.from, KeyObject.from.name, KeyObject.from.length);
for (const value of [undefined, null, {}, keyObject]) {
  try {
    KeyObject.from(value as any);
  } catch (error: any) {
    console.log(error.name, error.code);
  }
}
