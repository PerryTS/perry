// sizes: 50 400
// operation: one folder entry listed and its stat read, 100 per unit
import { mkdtempSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
const N = Number(process.argv[2] ?? 1);
const folder = mkdtempSync(join(tmpdir(), "bench-"));
for (let i = 0; i < 100; i++) writeFileSync(join(folder, "file" + i), "x".repeat(i));
let sum = 0;
for (let r = 0; r < N; r++) for (const e of readdirSync(folder, { withFileTypes: true })) if (e.isFile()) sum += statSync(join(folder, e.name)).size;
console.log(sum);
