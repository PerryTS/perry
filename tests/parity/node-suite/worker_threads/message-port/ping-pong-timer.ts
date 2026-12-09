import { MessageChannel } from "node:worker_threads";

// Two ports answering each other do not starve a due timer: the pump visits
// each port once per turn, so the timer runs long before the replies run out.
const CAP = 1_000_000;
const { port1, port2 } = new MessageChannel();
let replies = 0;
let stopped = false;
port1.on("message", (n: number) => {
  replies = n;
  if (!stopped && n < CAP) port1.postMessage(n + 1);
});
port2.on("message", (n: number) => {
  if (!stopped && n < CAP) port2.postMessage(n + 1);
});
setTimeout(() => {
  stopped = true;
  console.log("timer before cap:", replies < CAP);
  port1.close();
}, 20);
port2.postMessage(0);
