import "node:net";
import { parentPort, workerData } from "node:worker_threads";
import { serve } from "./tls_echo_rounds.ts";

// Keeps the loop turning and the collector busy beside the TLS traffic.
let busy = true;
let kept: object[] = [];
function churn() {
  for (let i = 0; i < 2000; i++) kept.push({ i, text: `item ${i}` });
  if (kept.length > 20000) kept = [];
  if (busy) setImmediate(churn);
}
churn();

const { server, echoed } = await serve(workerData.pem, workerData.connections, "worker");
server.close(() => {
  busy = false;
  parentPort!.postMessage(`${echoed}`);
});
