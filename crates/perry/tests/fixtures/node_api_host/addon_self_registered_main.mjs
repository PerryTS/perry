// The addon registers itself from a constructor, which the platform runs once
// per process, and every thread needs it.
import { createRequire } from "node:module";
import { Worker } from "node:worker_threads";

const require = createRequire(import.meta.url);

function inWorker() {
  return new Promise((resolve, reject) => {
    const worker = new Worker(new URL("./worker.mjs", import.meta.url));
    let message;
    worker.on("message", (value) => (message = value));
    worker.on("error", reject);
    worker.on("exit", (code) => resolve([message, code]));
  });
}

// First in workers alone, at the same time and one after another, then here.
console.log(JSON.stringify(await Promise.all([inWorker(), inWorker(), inWorker()])));
console.log(JSON.stringify(await inWorker()));
console.log(require("fixture-self-registered").answer);
console.log(JSON.stringify(await Promise.all([inWorker(), inWorker()])));
// Data of a package that is not compiled.
console.log(require("fixture-self-registered/package.json").version);
