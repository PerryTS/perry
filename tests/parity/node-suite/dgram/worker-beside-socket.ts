// Two threads, each with its UDP sockets. Every datagram has to reach the
// thread that owns the socket, and a thread stays alive for its own only: the
// worker exits while the main thread's socket is still bound.
import { Worker } from "node:worker_threads";
import { ask } from "../../../fixtures/programs/_helpers/dgram_echo_rounds.ts";

const watchdog = setTimeout(() => {
  console.log("STOPPED");
  process.exit(3);
}, 60000);

const worker = new Worker(
  new URL("../../../fixtures/programs/_helpers/dgram_beside_socket_worker.ts", import.meta.url),
  { workerData: { rounds: 500 } },
);
worker.on("error", (error: Error) => console.log("worker error", error.message));
const reported = new Promise<string>((resolve) => worker.on("message", resolve));
const exited = new Promise<number>((resolve) => worker.on("exit", resolve));

const { server, result } = await ask(1000, "main");
console.log("main", result);
console.log("worker", await reported);
console.log("worker exit", await exited, "main port open", (server.address() as { port: number }).port > 0);
await new Promise<void>((resolve) => server.close(() => resolve()));
clearTimeout(watchdog);
console.log("closed");
