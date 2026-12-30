// sizes: 20 100
// operation: one worker thread started and ended
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";
if (isMainThread) {
  const N = Number(process.argv[2] ?? 1);
  let sum = 0;
  for (let i = 0; i < N; i++) {
    await new Promise<void>((resolve, reject) => {
      const w = new Worker(new URL(import.meta.url), { workerData: i });
      w.on("message", (v: number) => { sum += v; }); w.on("error", reject); w.on("exit", () => resolve());
    });
  }
  console.log(sum);
} else {
  parentPort!.postMessage(workerData * 2);
}
