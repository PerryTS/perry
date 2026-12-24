// Destination of node-suite/worker_threads/worker-transfer-list-detaches.ts: takes the posts,
// answers the last one.
const { parentPort } = require("node:worker_threads");

parentPort.on("message", (m) => {
  if (m === "done") parentPort.postMessage("done");
});
