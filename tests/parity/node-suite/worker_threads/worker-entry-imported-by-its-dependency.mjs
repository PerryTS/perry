// The entry is also the entry of its worker, and a dependency imports it while
// it runs: on each thread the entry waits for its dependency.
import "./fixtures/imports_worker_entry.mjs";
import { Worker, isMainThread, parentPort } from "node:worker_threads";

const say = (text) => (isMainThread ? console.log(text) : parentPort.postMessage(text));
say(`entry body, ${globalThis.ran}`);
globalThis.say = say;
export const value = "entry";
if (isMainThread) {
  const worker = new Worker(new URL(import.meta.url));
  worker.on("message", (text) => console.log("worker:", text));
  worker.on("exit", (code) => console.log("exit", code));
}
