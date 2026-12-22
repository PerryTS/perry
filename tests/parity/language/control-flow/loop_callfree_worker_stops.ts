// A worker spinning in a call-free loop with no trip bound must still stop
// when the main thread terminates it.
import { Worker } from "node:worker_threads";
const w = new Worker(new URL("./fixtures/loop_callfree_spin_worker.ts", import.meta.url));
w.on("message", (m: string) => {
  console.log("worker says", m);
  setTimeout(() => { w.terminate().then((code: number) => console.log("terminated", code)); }, 50);
});
w.on("exit", (code: number) => console.log("exit", code));
