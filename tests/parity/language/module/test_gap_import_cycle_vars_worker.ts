// Main and a worker each evaluate the cycle on their own.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
import { list, register } from "./fixtures/import_cycle/vars_registry.ts";

if (isMainThread) {
  console.log("main", list(), register("main"));
  const worker = new Worker(new URL(import.meta.url));
  worker.on("message", (text) => console.log("worker", text));
  worker.on("exit", (code) => console.log("exit", code, list()));
} else {
  parentPort!.postMessage(list());
  register("worker");
  parentPort!.postMessage(list());
}
