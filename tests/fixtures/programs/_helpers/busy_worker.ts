import { parentPort } from "node:worker_threads";

// Uses no socket: its loop turns and its collector runs until it is told to stop.
let busy = true;
let kept: object[] = [];
let ticks = 0;
function churn() {
  for (let i = 0; i < 2000; i++) kept.push({ i, text: `item ${i}` });
  if (kept.length > 20000) kept = [];
  if (busy) setImmediate(churn);
}
const timer = setInterval(() => ticks++, 1);
churn();

await new Promise((resolve) => parentPort!.once("message", resolve));
busy = false;
clearInterval(timer);
parentPort!.postMessage(ticks > 0);
parentPort!.close();
