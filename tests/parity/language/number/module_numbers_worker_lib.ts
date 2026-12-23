// R-NUM-GLOBAL: main and a worker each evaluate a module of Number bindings.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
import { n, v, step, probe, first, lateNow } from "./fixtures/module_numbers_wlib.ts";
if (isMainThread) {
  step(); step();
  const w = new Worker(new URL(import.meta.url));
  w.on("message", (m) => { console.log("worker", JSON.stringify(m)); w.terminate().then(() => console.log("main", n + 1, v + 1, step(), probe(), first, lateNow())); });
} else {
  parentPort!.postMessage([first, probe(), step(), step(), n + 1, v + 1, lateNow()]);
}
