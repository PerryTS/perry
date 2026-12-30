// sizes: 1000 8000
// operation: one 4 KB file read with fs.promises
import { mkdtempSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
const N = Number(process.argv[2] ?? 1);
const file = join(mkdtempSync(join(tmpdir(), "bench-")), "in.txt");
writeFileSync(file, "a line of the file\n".repeat(216));
let sum = 0;
for (let i = 0; i < N; i++) sum += (await readFile(file, "utf8")).length;
console.log(sum);
