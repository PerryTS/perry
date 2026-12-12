// Worker-capable images keep the interrupt poll in a call-free for-of loop copy.
import { Worker } from "node:worker_threads";

const worker = new Worker(new URL("../../../fixtures/programs/_helpers/worker_terminate_forof_typed.ts", import.meta.url));
worker.on("message", () => {
  setTimeout(() => {
    worker.terminate().then((code: number) => console.log("terminated", code));
  }, 50);
});
