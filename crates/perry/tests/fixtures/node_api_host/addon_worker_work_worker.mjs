import { createRequire } from "node:module";
import { createServer } from "node:net";
import { parentPort } from "node:worker_threads";

const require = createRequire(import.meta.url);
const server = createServer((socket) => {
  console.log("the ended worker still serves");
  socket.destroy();
});
server.listen(0, "127.0.0.1", () => {
  const started = require("fixture-worker-work").begin();
  parentPort.postMessage([started, server.address().port]);
});
