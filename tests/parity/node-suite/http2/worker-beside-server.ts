// Two threads, each with an HTTP/2 server and its clients. Every event has to
// reach the thread that owns the session, and a thread stays alive for its own
// only: the worker exits while the main thread's server still listens.
import { Worker } from "node:worker_threads";
import { serve } from "../../../fixtures/programs/_helpers/http2_echo_rounds.ts";

const watchdog = setTimeout(() => {
  console.log("STOPPED");
  process.exit(3);
}, 60000);

const worker = new Worker(
  new URL("../../../fixtures/programs/_helpers/http2_beside_server_worker.ts", import.meta.url),
  { workerData: { sessions: 20 } },
);
worker.on("error", (error: Error) => console.log("worker error", error.message));
const reported = new Promise<string>((resolve) => worker.on("message", resolve));
const exited = new Promise<number>((resolve) => worker.on("exit", resolve));

const { server, result } = await serve(40, "main");
console.log("main", result);
console.log("worker", await reported);
console.log("worker exit", await exited, "main port open", (server.address() as { port: number }).port > 0);
await new Promise<void>((resolve) => server.close(() => resolve()));
clearTimeout(watchdog);
console.log("closed");
