// sizes: 20 160
// operation: 75 KB of text compressed with gzipSync
import { gzipSync, gunzipSync } from "node:zlib";
const N = Number(process.argv[2] ?? 1);
const text = Buffer.from(Array.from({ length: 2500 }, (_, i) => `{"id":${i},"name":"item ${(i * 7919) % 9973}"}\n`).join(""));
let packed = text;
for (let r = 0; r < N; r++) packed = gzipSync(text);
console.log(gunzipSync(packed).equals(text));
