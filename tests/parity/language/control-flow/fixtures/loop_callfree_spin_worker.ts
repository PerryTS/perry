import { parentPort } from "node:worker_threads";
const t = new Uint32Array(1024);
parentPort!.postMessage("spinning");
let x = 1, i = 0;
while (true) {
  x = (Math.imul(x, 1103515245) + 12345) | 0;
  t[i & 1023] = x;
  i = (i + 1) | 0;
  if (t[(x >>> 22) & 1023] === 7 && i < 0) break;
}
parentPort!.postMessage("never " + x);
