// sizes: 100 900
// operation: one listener added with once, called and removed, 1000 per unit
import { EventEmitter } from "node:events";
const N = Number(process.argv[2] ?? 1);
const e = new EventEmitter();
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { e.once("done", (v: number) => { sum += v; }); e.emit("done", i); }
console.log(sum, e.listenerCount("done"));
