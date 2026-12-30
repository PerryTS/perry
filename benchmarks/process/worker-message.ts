// sizes: 1000 10000
// operation: one object sent to a worker thread and back
import { Worker, isMainThread, parentPort } from "node:worker_threads";
if (isMainThread) {
  const N = Number(process.argv[2] ?? 1);
  let sum = 0, left = N;
  const w = new Worker(new URL(import.meta.url));
  w.on("message", (m: { id: number; tags: string[] }) => {
    sum += m.id + m.tags.length;
    if (--left > 0) w.postMessage({ id: left, tags: ["a", "b"] }); else { console.log(sum); void w.terminate(); }
  });
  w.postMessage({ id: left, tags: ["a", "b"] });
} else {
  parentPort!.on("message", (m) => parentPort!.postMessage(m));
}
