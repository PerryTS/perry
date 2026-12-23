// R-NUM-GLOBAL: a worker loads the same module and reads and steps its own binding.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
let n = 7;
var v = 3;
function step() { n++; v += 2; return n + 1; }
function probe() { return n + v; }
if (isMainThread) {
  step(); n = 100;
  const w = new Worker(new URL(import.meta.url));
  w.on("message", (m) => { console.log("worker", JSON.stringify(m)); w.terminate().then(() => console.log("main", n + 1, v + 1, step(), probe())); });
} else {
  parentPort!.postMessage([probe(), step(), step(), n + 1, v + 1]);
}
