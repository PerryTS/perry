import { parentPort } from "node:worker_threads";
// A call-free for-of over a typed array runs the loop copy without a GC poll;
// the interrupt poll at its back-edge must still let terminate() stop it.
const big = new Uint8Array(1 << 27);
big[7] = 1;
parentPort!.postMessage("ready");
let sum = 0;
while (true) {
  for (const v of big) {
    sum = (sum + v) | 0;
  }
}
