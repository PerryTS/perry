import { Worker } from "node:worker_threads";

// The files of a server that runs in a worker.
const worker = new Worker(new URL("./fixtures/file-worker.ts", import.meta.url));
worker.on("message", (text: string) => console.log("worker", text));
worker.on("error", (error: Error) => console.log("worker error", error.message));
worker.on("exit", (code: number) => console.log("worker exit", code));
