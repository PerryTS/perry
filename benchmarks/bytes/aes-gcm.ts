// sizes: 2000 20000
// operation: 1 KB encrypted and decrypted with AES-256-GCM
import { createCipheriv, createDecipheriv } from "node:crypto";
const N = Number(process.argv[2] ?? 1);
const key = Buffer.alloc(32, 7), iv = Buffer.alloc(12, 9), text = "secret".repeat(171);
let sum = 0;
for (let r = 0; r < N; r++) {
  const c = createCipheriv("aes-256-gcm", key, iv);
  const sealed = Buffer.concat([c.update(text, "utf8"), c.final()]);
  const d = createDecipheriv("aes-256-gcm", key, iv).setAuthTag(c.getAuthTag());
  sum += Buffer.concat([d.update(sealed), d.final()]).toString("utf8").length;
}
console.log(sum);
