// R-IMPORT-CONST: a worker's entry module can be the importer on the cycle.
import { Worker } from "node:worker_threads";
const worker = new Worker(new URL("./fixtures/import_const/worker_cycle.ts", import.meta.url));
worker.on("message", (m) => console.log("worker", JSON.stringify(m)));
worker.on("error", (e) => console.log("error", (e as Error).name));
worker.on("exit", (code) => console.log("exit", code));
