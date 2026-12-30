// sizes: 4 32
// operation: 1 MB of a file read by lines
import { createReadStream, createWriteStream, appendFileSync, writeFileSync, statSync, unlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { createInterface } from "node:readline";
const N = Number(process.argv[2] ?? 1);
const src = `${tmpdir()}/perry-bench-${process.pid}.in`, dst = `${tmpdir()}/perry-bench-${process.pid}.out`;
const line = "the quick brown fox jumps over the lazy dog 0123\n";
const block = Buffer.from(line.repeat(21400));
writeFileSync(src, block);
for (let i = 1; i < N; i++) appendFileSync(src, block);
let n = 0, len = 0;
for await (const l of createInterface({ input: createReadStream(src) })) { n++; len += l.length; }
console.log(n, len); unlinkSync(src);
