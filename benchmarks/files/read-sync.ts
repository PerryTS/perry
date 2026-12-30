// sizes: 2000 20000
// operation: one 4 KB file read with readFileSync
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const N = Number(process.argv[2] ?? 1);
const file = join(mkdtempSync(join(tmpdir(), "bench-")), "in.txt");
writeFileSync(file, "a line of the file\n".repeat(216));
let sum = 0;
for (let i = 0; i < N; i++) sum += readFileSync(file, "utf8").length;
console.log(sum);
