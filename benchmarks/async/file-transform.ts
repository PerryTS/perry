// sizes: 8 64
// operation: 1 MB of a file through a Transform
import { createReadStream, createWriteStream, appendFileSync, writeFileSync, statSync, unlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { pipeline } from "node:stream/promises";
import { Transform } from "node:stream";
const N = Number(process.argv[2] ?? 1);
const src = `${tmpdir()}/perry-bench-${process.pid}.in`, dst = `${tmpdir()}/perry-bench-${process.pid}.out`;
const line = "the quick brown fox jumps over the lazy dog 0123\n";
const block = Buffer.from(line.repeat(21400));
writeFileSync(src, block);
for (let i = 1; i < N; i++) appendFileSync(src, block);
let lines = 0;
const up = new Transform({ transform(chunk, _enc, cb) { const s = chunk.toString("latin1").toUpperCase(); lines += s.split("\n").length - 1; cb(null, s); } });
await pipeline(createReadStream(src), up, createWriteStream(dst));
console.log(statSync(dst).size, lines); unlinkSync(src); unlinkSync(dst);
