import net from "node:net";
import { parentPort } from "node:worker_threads";

// Every loop turn has an immediate to run, which takes a while and queues the next.
let busy = true;
let kept: object[] = [];
function churn() {
  for (let i = 0; i < 2000; i++) kept.push({ i, text: `item ${i}` });
  if (kept.length > 20000) kept = [];
  if (busy) setImmediate(churn);
}
churn();

const server = net.createServer((socket) => socket.on("data", (chunk) => socket.end(chunk)));
server.listen(0, "127.0.0.1", () => {
  parentPort!.postMessage((server.address() as net.AddressInfo).port);
});
parentPort!.once("message", () => {
  server.close(() => (busy = false));
  parentPort!.close();
});
