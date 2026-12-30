// sizes: 20 160
// operation: one object read from a Readable with for await, 1000 per unit
import { Readable } from "node:stream";
const N = Number(process.argv[2] ?? 1);
let i = 0, sum = 0;
const source = new Readable({ objectMode: true, read() { this.push(i < N * 1000 ? { id: i++ } : null); } });
for await (const row of source) sum += row.id;
console.log(sum);
