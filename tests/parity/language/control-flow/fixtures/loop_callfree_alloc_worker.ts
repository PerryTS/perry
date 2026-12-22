import { parentPort } from "node:worker_threads";
let keep: number[][] = [];
let total = 0;
for (let r = 0; r < 300; r++) {
  const a: number[] = [];
  for (let j = 0; j < 1000; j++) a.push(j * r);
  keep.push(a);
  if (keep.length > 50) keep = keep.slice(25);
  total += a.length;
}
parentPort!.postMessage(total + keep.length);
