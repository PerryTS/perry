// Destination of test_gap_worker_transfer_list_detaches.ts: takes the posts,
// answers the last one.
const { parentPort } = require("node:worker_threads");

parentPort.on("message", (m) => {
  if (m === "done") parentPort.postMessage("done");
});
