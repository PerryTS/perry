// A worker is terminated while its addon still works on another thread.
import { createRequire } from "node:module";
import { connect } from "node:net";
import { Worker } from "node:worker_threads";

const require = createRequire(import.meta.url);

async function terminatedAtWork() {
  const worker = new Worker(new URL("./worker.mjs", import.meta.url));
  const [started, port] = await new Promise((resolve) => worker.on("message", resolve));
  const ended = worker.terminate();
  // While the worker waits for its addon, its own listeners are silent.
  connect(port, "127.0.0.1").on("error", () => {});
  await ended;
  return started;
}

// Only the worker has loaded the addon.
console.log("alone", await terminatedAtWork());
// The main thread has loaded it too.
console.log("main", typeof require("fixture-worker-work").begin);
console.log("shared", await terminatedAtWork());
setTimeout(() => {
  console.log("the process does not end");
  process.exit(3);
}, 5000).unref();
