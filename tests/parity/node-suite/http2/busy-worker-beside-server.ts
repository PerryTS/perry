// HTTP/2 on the main thread beside a busy worker that has no socket: every
// event has to reach the main thread.
import { Worker } from "node:worker_threads";
import { serve } from "../../../fixtures/programs/_helpers/http2_echo_rounds.ts";

const watchdog = setTimeout(() => {
  console.log("STOPPED");
  process.exit(3);
}, 60000);

const worker = new Worker(
  new URL("../../../fixtures/programs/_helpers/busy_worker.ts", import.meta.url),
);
worker.on("error", (error: Error) => console.log("worker error", error.message));
const exited = new Promise<number>((resolve) => worker.on("exit", resolve));

const { server, result } = await serve(40, "main");
console.log("main", result);
const ticked = new Promise<boolean>((resolve) => worker.on("message", resolve));
worker.postMessage("stop");
console.log("worker ticked", await ticked, "exit", await exited);
await new Promise<void>((resolve) => server.close(() => resolve()));
clearTimeout(watchdog);
console.log("closed");
