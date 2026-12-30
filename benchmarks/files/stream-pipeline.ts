// sizes: 20 160
// operation: one object through a Transform into a Writable, 1000 per unit
import { Readable, Transform, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";
const N = Number(process.argv[2] ?? 1);
let i = 0, sum = 0;
await pipeline(
  new Readable({ objectMode: true, read() { this.push(i < N * 1000 ? { id: i++ } : null); } }),
  new Transform({ objectMode: true, transform(row, _enc, done) { done(null, { double: row.id * 2 }); } }),
  new Writable({ objectMode: true, write(row, _enc, done) { sum += row.double; done(); } }),
);
console.log(sum);
