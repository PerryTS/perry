// sizes: 200 1200
// operation: one emit with two listeners, 1000 per unit
import { EventEmitter } from "node:events";
const N = Number(process.argv[2] ?? 1);
const e = new EventEmitter();
let sum = 0;
e.on("data", (a: number, b: number) => { sum += a + b; });
e.on("data", (a: number) => { sum -= a; });
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) e.emit("data", i, r);
console.log(sum);
