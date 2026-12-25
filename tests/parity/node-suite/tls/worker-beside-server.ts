// Two threads, each with a TLS server and its clients. Every event has to reach
// the thread that owns the socket, and a thread stays alive for its own TLS
// handles only: the worker exits while the main thread's server still listens.
import { readFileSync } from "node:fs";
import "node:net";
import { Worker } from "node:worker_threads";
import { serve } from "../../../fixtures/programs/_helpers/tls_echo_rounds.ts";

const read = (name: string) =>
  readFileSync(new URL(`./fixtures/${name}`, import.meta.url), "utf8");
const pem = { key: read("localhost-key.pem"), cert: read("localhost-cert.pem") };

const watchdog = setTimeout(() => {
  console.log("STOPPED");
  process.exit(3);
}, 60000);

const worker = new Worker(
  new URL("../../../fixtures/programs/_helpers/tls_beside_server_worker.ts", import.meta.url),
  { workerData: { pem, connections: 100 } },
);
worker.on("error", (error: Error) => console.log("worker error", error.message));
const reported = new Promise<string>((resolve) => worker.on("message", resolve));
const exited = new Promise<number>((resolve) => worker.on("exit", resolve));

const { server, echoed } = await serve(pem, 200, "main");
console.log("main", echoed);
console.log("worker", await reported);
console.log("worker exit", await exited, "main listening", server.listening);
await new Promise<void>((resolve) => server.close(() => resolve()));
clearTimeout(watchdog);
console.log("closed");
