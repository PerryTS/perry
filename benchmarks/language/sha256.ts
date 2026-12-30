// sizes: 5000 50000
// operation: one SHA-256 of a short text
import { createHash } from "node:crypto";
const N = Number(process.argv[2] ?? 1);
let h = "seed";
for (let r = 0; r < N; r++) h = createHash("sha256").update(h).digest("hex");
console.log(h);
