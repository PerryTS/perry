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
