// A long call-free loop on the main thread (a bit walk with no trip bound)
// while a worker allocates; then the main thread allocates and checks its
// objects survive collections around a call-free loop.
import { Worker } from "node:worker_threads";
const w = new Worker(new URL("./fixtures/loop_callfree_alloc_worker.ts", import.meta.url));
const bits = new Int32Array(1 << 12);
for (let i = 0; i < bits.length; i++) bits[i] = (i * 2654435761) | 0;
function walk(rounds: number): number {
  let node = 0, steps = 0, h = 0;
  while (true) {
    const b = (bits[node & 4095] >>> (steps & 31)) & 1;
    node = (node * 2 + 1 + b) & 0xffff;
    h = (h * 33 + node) | 0;
    steps++;
    if (node === 0 || steps >= rounds) break;
  }
  return h;
}
let objs: { v: number; s: string }[] = [];
let hs = 0;
for (let r = 0; r < 40; r++) {
  for (let j = 0; j < 2000; j++) objs.push({ v: j + r, s: "o" + (j % 97) });
  hs = (hs + walk(200000 + r)) | 0;
  if (objs.length > 20000) objs = objs.slice(10000);
}
let sum = 0;
for (const o of objs) sum += o.v + o.s.length;
w.on("message", (m: number) => { console.log("main", hs, sum, objs.length, "worker", m); w.terminate(); });
