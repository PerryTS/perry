import { Worker, isMainThread, parentPort } from "node:worker_threads";

// The program ends while its workers map and unmap memory.
if (isMainThread) {
  let started = 0;
  for (let i = 0; i < 4; i++) {
    const worker = new Worker(new URL("./program-ends-while-workers-run.ts", import.meta.url));
    worker.on("message", () => {
      if (++started === 4) console.log("all started");
    });
    worker.unref();
  }
  const wait = setInterval(() => {
    if (started === 4) clearInterval(wait);
  }, 5);
} else {
  parentPort!.postMessage("started");
  for (;;) {
    for (let i = 0; i < 8; i++) new Array(400000).fill(i);
  }
}
