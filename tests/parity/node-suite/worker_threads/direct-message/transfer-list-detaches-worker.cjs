// Destination of test_gap_transfer_list_detaches.ts: accepts direct messages.
const { parentPort } = require("node:worker_threads");

process.on("workerMessage", () => {});
parentPort.on("message", () => {});
