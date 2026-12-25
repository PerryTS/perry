import { parentPort, workerData } from "node:worker_threads";
import { ask } from "./dgram_echo_rounds.ts";

// Keeps the loop turning and the collector busy beside the UDP traffic.
let busy = true;
let kept: object[] = [];
function churn() {
  for (let i = 0; i < 2000; i++) kept.push({ i, text: `item ${i}` });
  if (kept.length > 20000) kept = [];
  if (busy) setImmediate(churn);
}
churn();

ask(workerData.rounds, "worker").then(({ server, result }) =>
  server.close(() => {
    busy = false;
    parentPort!.postMessage(result);
  }),
);
