// sizes: 40000 300000
// operation: one HMAC-SHA256 of 100 bytes
import { createHmac } from "node:crypto";
const N = Number(process.argv[2] ?? 1);
const text = "x".repeat(100);
let last = "";
for (let r = 0; r < N; r++) last = createHmac("sha256", "a secret").update(text).digest("base64");
console.log(last);
