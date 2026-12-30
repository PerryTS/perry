// sizes: 500 4000
// operation: one 4 KB file written with writeFileSync
import { mkdtempSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const N = Number(process.argv[2] ?? 1);
const folder = mkdtempSync(join(tmpdir(), "bench-"));
const text = "a line of the file\n".repeat(216);
for (let i = 0; i < N; i++) writeFileSync(join(folder, "out" + (i % 50)), text);
console.log(statSync(join(folder, "out0")).size);
