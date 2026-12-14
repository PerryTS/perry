// createCipheriv/createDecipheriv reached as values: through a namespace that
// also reads a non-export (`crypto.fips`), and as detached references.
import * as crypto from "node:crypto";

const key = Buffer.alloc(32, 7);
const iv = Buffer.alloc(16, 3);

console.log(typeof crypto.createCipheriv("aes-256-cbc", key, iv));
console.log(typeof crypto.fips);

const encrypt: any = crypto.createCipheriv;
const decrypt: any = crypto.createDecipheriv;
const cipher = encrypt("aes-256-cbc", key, iv);
const sealed = Buffer.concat([cipher.update("value form"), cipher.final()]);
console.log(sealed.toString("hex"));
const decipher = decrypt("aes-256-cbc", key, iv);
console.log(Buffer.concat([decipher.update(sealed), decipher.final()]).toString());

// Invalid arguments throw Node's errors on both paths instead of being read
// as raw pointers.
const invalid: any[][] = [
  [1, key, iv],
  ["aes-256-cbc", 1.1, iv],
  ["aes-256-cbc", key, {}],
  ["aes-256-cbc", key],
  ["aes-256-cbc", key, null],
];
for (const args of invalid) {
  for (const create of [crypto.createCipheriv, encrypt] as any[]) {
    try {
      create(...args);
      console.log("no throw");
    } catch (e: any) {
      console.log(e.code, e.message);
    }
  }
}
try {
  crypto.createCipheriv("aes-256-cbc", 1.1 as any, iv);
} catch (e: any) {
  console.log("direct", e.code);
}
console.log(typeof crypto.createCipheriv("aes-256-ecb", key, null));
