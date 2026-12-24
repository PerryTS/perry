// Destination of node-suite/worker_threads/direct-message/transfer-list-detaches.ts: accepts direct messages.
const { parentPort } = require("node:worker_threads");

process.on("workerMessage", () => {});
parentPort.on("message", () => {});
