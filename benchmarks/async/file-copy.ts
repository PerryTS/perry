// sizes: 32 512
// operation: 1 MB of a file copied with streams
import { createReadStream, createWriteStream, appendFileSync, writeFileSync, statSync, unlinkSync } from "node:fs";
import { tmpdir } from "node:os";
const N = Number(process.argv[2] ?? 1);
const src = `${tmpdir()}/perry-bench-${process.pid}.in`, dst = `${tmpdir()}/perry-bench-${process.pid}.out`;
const line = "the quick brown fox jumps over the lazy dog 0123\n";
const block = Buffer.from(line.repeat(21400));
writeFileSync(src, block);
for (let i = 1; i < N; i++) appendFileSync(src, block);
createReadStream(src).pipe(createWriteStream(dst)).on("finish", () => { console.log(statSync(dst).size); unlinkSync(src); unlinkSync(dst); });
